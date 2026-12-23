/*
 * End-to-end test against a running Floor (see tests/e2e/run.sh): claim with a claim code, get
 * a token, connect to Floor's broker, publish telemetry and health, then answer the command
 * and apply the settings the script sends, and leave.
 *
 * It carries its own small MQTT 3.1.1 client (plain TCP, QoS 0 and 1), so the test needs no
 * MQTT library; the SDK only sees the transport interface, as with any client.
 *
 *   FLOOR_URL, FLOOR_MQTT_HOST, FLOOR_MQTT_PORT, FLOOR_PROJECT, FLOOR_HARDWARE_ID,
 *   FLOOR_CLAIM_CODE, FLOOR_KEY, FLOOR_WAIT_SECONDS (for the command; default 30)
 */
#define _POSIX_C_SOURCE 200809L
#include "floor/floor.h"
#include "floor/floor_json.h"
#include "floor_http_posix.h"
#include "floor_openssl.h"

#include <netdb.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

/* ---- A small MQTT 3.1.1 client -------------------------------------------------------------- */

typedef struct {
    const char *host;
    const char *port;
    int fd;
    uint16_t next_id;
    time_t last_sent;
    /* PUBACKs and SUBACKs that came while a nested wait (a publish from inside a callback)
     * was reading: (type << 16) | packet id. */
    uint32_t early[8];
    uint8_t buf[16384];
} mini_t;

static floor_device_t dev;

static int send_all(mini_t *m, const uint8_t *p, size_t n)
{
    while (n) {
        ssize_t w = send(m->fd, p, n, 0);
        if (w <= 0)
            return -1;
        p += w;
        n -= (size_t)w;
    }
    m->last_sent = time(NULL);
    return 0;
}

static int recv_all(mini_t *m, uint8_t *p, size_t n)
{
    while (n) {
        ssize_t r = recv(m->fd, p, n, 0);
        if (r <= 0)
            return -1;
        p += r;
        n -= (size_t)r;
    }
    return 0;
}

static size_t put_len(uint8_t *p, size_t len)
{
    size_t n = 0;
    do {
        uint8_t b = (uint8_t)(len % 128);
        len /= 128;
        p[n++] = (uint8_t)(len ? b | 0x80 : b);
    } while (len);
    return n;
}

static size_t put_str(uint8_t *p, const char *s, size_t len)
{
    p[0] = (uint8_t)(len >> 8);
    p[1] = (uint8_t)len;
    memcpy(p + 2, s, len);
    return len + 2;
}

/* Send a packet: fixed header byte, then `body`. */
static int send_packet(mini_t *m, uint8_t type, const uint8_t *body, size_t len)
{
    uint8_t head[5];
    size_t n;
    head[0] = type;
    n = 1 + put_len(head + 1, len);
    if (send_all(m, head, n) != 0)
        return -1;
    return len ? send_all(m, body, len) : 0;
}

/* Read one packet into m->buf. Returns its type byte, 0 on timeout, -1 on a closed connection. */
static int read_packet(mini_t *m, size_t *len, int timeout_ms)
{
    struct timeval tv;
    uint8_t type, b;
    size_t rl = 0, mult = 1;
    ssize_t r;
    tv.tv_sec = timeout_ms / 1000;
    tv.tv_usec = (timeout_ms % 1000) * 1000;
    setsockopt(m->fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
    r = recv(m->fd, &type, 1, 0);
    if (r == 0)
        return -1;
    if (r < 0)
        return 0;
    tv.tv_sec = 10;
    tv.tv_usec = 0;
    setsockopt(m->fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
    do {
        if (recv_all(m, &b, 1) != 0)
            return -1;
        rl += (b & 127) * mult;
        mult *= 128;
    } while (b & 128);
    if (rl > sizeof m->buf - 1 || recv_all(m, m->buf, rl) != 0)
        return -1;
    *len = rl;
    return type;
}

/* Handle a packet that isn't the one being waited for: deliver PUBLISHes to the SDK. */
static int dispatch(mini_t *m, int type, size_t len)
{
    if ((type & 0xF0) == 0x30) {
        int qos = (type >> 1) & 3;
        size_t tl = (size_t)m->buf[0] << 8 | m->buf[1], off = 2 + tl;
        char topic[256];
        uint16_t id = 0;
        if (tl >= sizeof topic || off > len)
            return -1;
        memcpy(topic, m->buf + 2, tl);
        topic[tl] = '\0';
        if (qos) {
            id = (uint16_t)(m->buf[off] << 8 | m->buf[off + 1]);
            off += 2;
        }
        {
            /* The SDK may publish while handling it, which reuses m->buf: copy the payload. */
            static uint8_t payload[16384];
            size_t plen = len - off;
            memcpy(payload, m->buf + off, plen);
            if (qos) {
                uint8_t ack[2] = {(uint8_t)(id >> 8), (uint8_t)id};
                send_packet(m, 0x40, ack, 2);
            }
            floor_handle_message(&dev, topic, payload, plen);
        }
    }
    return 0;
}

/* Wait for a packet of `want` type (and packet id), handling others meanwhile. */
static int wait_for(mini_t *m, uint8_t want, uint16_t id, uint8_t *code)
{
    time_t until = time(NULL) + 10;
    size_t i;
    while (time(NULL) < until) {
        size_t len = 0;
        int type;
        /* Already taken by a nested wait (a callback publishing while we waited)? */
        for (i = 0; id && i < 8; i++)
            if (m->early[i] == ((uint32_t)want << 16 | id)) {
                m->early[i] = 0;
                if (code)
                    *code = 0; /* a granted QoS or success: refusals aren't kept */
                return 0;
            }
        type = read_packet(m, &len, 1000);
        if (type < 0)
            return -1;
        if (type == 0)
            continue;
        if ((type & 0xF0) == want && (id == 0 || (len >= 2 && (m->buf[0] << 8 | m->buf[1]) == id))) {
            if (code)
                *code = want == 0x20 ? m->buf[1] : m->buf[2];
            return 0;
        }
        if (((type & 0xF0) == 0x40 || ((type & 0xF0) == 0x90 && len >= 3 && m->buf[2] != 0x80)) &&
            len >= 2) {
            /* An outer wait's acknowledgment: keep it for them. */
            for (i = 0; i < 8; i++)
                if (!m->early[i]) {
                    m->early[i] = (uint32_t)(type & 0xF0) << 16 | (uint32_t)(m->buf[0] << 8 | m->buf[1]);
                    break;
                }
            continue;
        }
        if (dispatch(m, type, len) != 0)
            return -1;
    }
    return -1;
}

static int mini_connect(void *ctx, const char *client_id, const char *username, const char *password)
{
    mini_t *m = (mini_t *)ctx;
    struct addrinfo hints, *res;
    uint8_t body[2048], code = 0xFF;
    size_t n = 0;
    memset(&hints, 0, sizeof hints);
    hints.ai_socktype = SOCK_STREAM;
    if (getaddrinfo(m->host, m->port, &hints, &res) != 0)
        return -1;
    m->fd = socket(res->ai_family, res->ai_socktype, res->ai_protocol);
    if (m->fd < 0 || connect(m->fd, res->ai_addr, res->ai_addrlen) != 0) {
        freeaddrinfo(res);
        return -1;
    }
    freeaddrinfo(res);
    n += put_str(body + n, "MQTT", 4);
    body[n++] = 4;    /* 3.1.1 */
    body[n++] = 0xC2; /* username, password, clean session */
    body[n++] = 0;
    body[n++] = 30; /* keep-alive */
    if (strlen(client_id) + strlen(username) + strlen(password) + 20 > sizeof body)
        return -1;
    n += put_str(body + n, client_id, strlen(client_id));
    n += put_str(body + n, username, strlen(username));
    n += put_str(body + n, password, strlen(password));
    if (send_packet(m, 0x10, body, n) != 0 || wait_for(m, 0x20, 0, &code) != 0 || code != 0) {
        fprintf(stderr, "e2e: CONNACK %d\n", code);
        close(m->fd);
        m->fd = -1;
        return -1;
    }
    return 0;
}

static int mini_subscribe(void *ctx, const char *topic, int qos)
{
    mini_t *m = (mini_t *)ctx;
    uint8_t body[300], code = 0x80;
    uint16_t id = ++m->next_id;
    size_t n = 0, tl = strlen(topic);
    if (tl > 256)
        return -1;
    body[n++] = (uint8_t)(id >> 8);
    body[n++] = (uint8_t)id;
    n += put_str(body + n, topic, tl);
    body[n++] = (uint8_t)qos;
    if (send_packet(m, 0x82, body, n) != 0 || wait_for(m, 0x90, id, &code) != 0)
        return -1;
    return code == 0x80 ? -1 : 0;
}

static int mini_publish(void *ctx, const char *topic, const void *payload, size_t len, int qos,
                        int retain)
{
    mini_t *m = (mini_t *)ctx;
    static uint8_t body[8192];
    uint16_t id = 0;
    size_t n = 0, tl = strlen(topic);
    if (tl + len + 4 > sizeof body)
        return -1;
    n += put_str(body + n, topic, tl);
    if (qos) {
        id = ++m->next_id;
        body[n++] = (uint8_t)(id >> 8);
        body[n++] = (uint8_t)id;
    }
    memcpy(body + n, payload, len);
    n += len;
    if (send_packet(m, (uint8_t)(0x30 | (qos ? 2 : 0) | (retain ? 1 : 0)), body, n) != 0)
        return -1;
    return qos ? wait_for(m, 0x40, id, NULL) : 0;
}

static void mini_disconnect(void *ctx)
{
    mini_t *m = (mini_t *)ctx;
    if (m->fd >= 0) {
        send_packet(m, 0xE0, NULL, 0);
        close(m->fd);
    }
    m->fd = -1;
}

/* ---- The test device ------------------------------------------------------------------------ */

static int answered, configured;

static int64_t now_s(void *user)
{
    (void)user;
    return (int64_t)time(NULL);
}

static void on_command(floor_device_t *d, const floor_command_t *cmd, void *user)
{
    floor_json_value_t v;
    int64_t sw = -1;
    char result[64];
    (void)user;
    printf("e2e: command %s %.*s\n", cmd->name, (int)cmd->args_len, cmd->args);
    if (floor_json_find(cmd->args, cmd->args_len, "switch", &v) == 1)
        floor_json_int(&v, &sw);
    snprintf(result, sizeof result, "{\"switch\":%lld,\"state\":\"on\"}", (long long)sw);
    if (floor_ack_command(d, cmd->id, result) == FLOOR_OK)
        answered++;
}

static void on_config(floor_device_t *d, const floor_desired_t *desired, void *user)
{
    char config[512];
    (void)user;
    printf("e2e: config v%lld %.*s\n", (long long)desired->version, (int)desired->config_len,
           desired->config);
    if (desired->config_len >= sizeof config)
        return;
    memcpy(config, desired->config, desired->config_len);
    config[desired->config_len] = '\0';
    if (floor_report_state(d, desired->version, config) == FLOOR_OK && desired->version > 0)
        configured++;
}

static const char *env(const char *name, const char *fallback)
{
    const char *v = getenv(name);
    return v && *v ? v : fallback;
}

#define FAIL(...)                         \
    do {                                  \
        fprintf(stderr, "e2e: " __VA_ARGS__); \
        fprintf(stderr, "\n");            \
        return 1;                         \
    } while (0)

int main(void)
{
    static mini_t mini;
    floor_openssl_key_t key;
    floor_options_t opt;
    int rc, created;
    time_t until;
    char telemetry[64];

    mini.host = env("FLOOR_MQTT_HOST", "127.0.0.1");
    mini.port = env("FLOOR_MQTT_PORT", "1883");
    mini.fd = -1;
    if (floor_openssl_load_or_create(&key, env("FLOOR_KEY", "./e2e.key"), &created) != FLOOR_OK)
        FAIL("can't make a key");

    memset(&opt, 0, sizeof opt);
    opt.url = env("FLOOR_URL", "http://127.0.0.1:8080");
    opt.project = getenv("FLOOR_PROJECT");
    opt.hardware_id = getenv("FLOOR_HARDWARE_ID");
    opt.claim_code = getenv("FLOOR_CLAIM_CODE");
    opt.kind = env("FLOOR_KIND", "sdk-e2e");
    opt.firmware_version = "c-e2e-" FLOOR_SDK_VERSION;
    opt.transport.ctx = &mini;
    opt.transport.http_post = floor_http_posix_post;
    opt.transport.mqtt_connect = mini_connect;
    opt.transport.mqtt_subscribe = mini_subscribe;
    opt.transport.mqtt_publish = mini_publish;
    opt.transport.mqtt_disconnect = mini_disconnect;
    opt.signer = floor_openssl_signer(&key);
    opt.now = now_s;
    opt.on_command = on_command;
    opt.on_config = on_config;
    if (!opt.project || !opt.hardware_id)
        FAIL("set FLOOR_PROJECT and FLOOR_HARDWARE_ID");
    if ((rc = floor_init(&dev, &opt)) != FLOOR_OK)
        FAIL("init: %s", floor_strerror(rc));

    if ((rc = floor_claim(&dev)) != FLOOR_OK)
        FAIL("claim: %s (HTTP %d) %s", floor_strerror(rc), dev.http_status, dev.resp);
    printf("e2e: claimed, status %s, key %s\n", dev.status == FLOOR_ACTIVE ? "active" : "pending",
           dev.key_fingerprint);
    if (dev.status != FLOOR_ACTIVE)
        FAIL("an auto-approve claim code should make it active");

    if ((rc = floor_fetch_token(&dev)) != FLOOR_OK)
        FAIL("token: %s (HTTP %d) %s", floor_strerror(rc), dev.http_status, dev.resp);
    printf("e2e: token for %s, %zu bytes, expires in %lld s\n", dev.username, strlen(dev.token),
           (long long)(dev.token_expires_at - now_s(NULL)));

    if ((rc = floor_connect(&dev)) != FLOOR_OK)
        FAIL("connect: %s", floor_strerror(rc));
    printf("e2e: connected\n");

    /* Another device's topic is refused by the broker. */
    if (mini_subscribe(&mini, "sac/SOMEONE-ELSE/#", 1) == 0)
        FAIL("the broker let it subscribe to another device's topics");
    printf("e2e: another device's topics refused\n");

    snprintf(telemetry, sizeof telemetry, "{\"temp_c\":21.5,\"lamps_on\":4}");
    if (floor_publish_telemetry(&dev, telemetry) != FLOOR_OK ||
        floor_publish_health(&dev, "{\"uptime_s\":1,\"rssi_dbm\":-61}") != FLOOR_OK)
        FAIL("publish failed");
    printf("e2e: published telemetry %s\n", telemetry);
    printf("e2e: ready\n");
    fflush(stdout);

    until = time(NULL) + atoi(env("FLOOR_WAIT_SECONDS", "30"));
    while (time(NULL) < until && !(answered && configured)) {
        size_t len = 0;
        int type = read_packet(&mini, &len, 500);
        if (type < 0)
            FAIL("the broker closed the connection");
        if (type > 0)
            dispatch(&mini, type, len);
        if (time(NULL) - mini.last_sent >= 20)
            send_packet(&mini, 0xC0, NULL, 0);
        if (floor_tick(&dev) != FLOOR_OK)
            FAIL("tick failed");
    }
    /* One more telemetry message, after the script's type is in place. */
    floor_publish_telemetry(&dev, "{\"temp_c\":22.5,\"lamps_on\":5}");

    /* Offline: readings wait in the outbox, each with its own time, and go as one
     * telemetry/batch message after the next connect (this client returns from a QoS 1
     * publish once the broker acknowledged it). */
    {
        static char box[4096];
        char r[96];
        int i;
        floor_disconnect(&dev);
        floor_outbox_init(&dev, box, sizeof box);
        for (i = 0; i < 3; i++) {
            snprintf(r, sizeof r, "{\"temp_c\":%d.5,\"ts\":%lld}", 18 + i,
                     (long long)(now_s(NULL) - 300 + i * 60));
            if (floor_publish_telemetry(&dev, r) != FLOOR_OK)
                FAIL("keeping a reading offline failed");
        }
        printf("e2e: %zu readings wait offline\n", floor_outbox_stats(&dev).queued);
        if ((rc = floor_connect(&dev)) != FLOOR_OK)
            FAIL("connecting again: %s", floor_strerror(rc));
        until = time(NULL) + 10;
        while (floor_outbox_stats(&dev).queued > 0 && time(NULL) < until) {
            size_t len = 0;
            int type = read_packet(&mini, &len, 500);
            if (type > 0)
                dispatch(&mini, type, len);
            floor_tick(&dev);
        }
        if (floor_outbox_stats(&dev).queued != 0 || floor_outbox_stats(&dev).sent != 3)
            FAIL("the outbox should have sent its 3 readings");
        printf("e2e: the outbox sent its backlog in a batch\n");
        /* Online it goes through the outbox too, and leaves once it's acknowledged. */
        if (floor_publish_telemetry(&dev, "{\"temp_c\":23.5}") != FLOOR_OK ||
            floor_outbox_stats(&dev).queued != 0 || floor_outbox_stats(&dev).sent != 4)
            FAIL("a reading taken online should be acknowledged at once");
    }
    floor_disconnect(&dev);
    floor_openssl_free(&key);
    if (!answered)
        FAIL("no command came");
    if (!configured)
        FAIL("no settings came");
    printf("e2e: answered %d command(s), applied settings: ok\n", answered);
    return 0;
}
