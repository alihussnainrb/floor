/*
 * A Floor device on Linux: paho.mqtt.c for MQTT, the POSIX port for HTTPS, a key file.
 *
 * It claims itself, waits for approval if it has to, connects, publishes telemetry (kept in a file
 * until Floor has it) and health, answers commands, applies settings and reports what it runs,
 * and acts out firmware updates.
 *
 *   FLOOR_URL          Floor's URL                    (http://127.0.0.1:8080)
 *   FLOOR_MQTT         the broker: tcp://host:1883 or ssl://host:8883   (tcp://127.0.0.1:1883)
 *   FLOOR_PROJECT      the project's slug             (required)
 *   FLOOR_HARDWARE_ID  this device's hardware ID      (required)
 *   FLOOR_CLAIM_CODE   the code on its label          (optional)
 *   FLOOR_KEY          where its key lives            (./<hardware id>.key)
 *   FLOOR_OUTBOX       where readings wait for Floor  (./<hardware id>.outbox)
 *   FLOOR_RUN_SECONDS  stop after this long           (0: run until killed)
 */
#define _POSIX_C_SOURCE 200809L
#include "floor/floor.h"
#include "floor/floor_json.h"
#include "floor_http_posix.h"
#include "floor_openssl.h"

#include <MQTTClient.h>

#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

/* ---- The MQTT half of the transport, on paho's synchronous client ------------------------- */

typedef struct {
    MQTTClient client;
    int created;
    const char *uri;
} paho_t;

static int paho_connect(void *ctx, const char *client_id, const char *username, const char *password)
{
    paho_t *p = (paho_t *)ctx;
    MQTTClient_connectOptions opts = MQTTClient_connectOptions_initializer;
    MQTTClient_SSLOptions ssl = MQTTClient_SSLOptions_initializer;
    if (p->created) {
        MQTTClient_destroy(&p->client);
        p->created = 0;
    }
    if (MQTTClient_create(&p->client, p->uri, client_id, MQTTCLIENT_PERSISTENCE_NONE, NULL) !=
        MQTTCLIENT_SUCCESS)
        return -1;
    p->created = 1;
    opts.keepAliveInterval = 30;
    opts.cleansession = 1;
    opts.username = username;
    opts.password = password;
    opts.MQTTVersion = MQTTVERSION_3_1_1;
    if (strncmp(p->uri, "ssl://", 6) == 0 || strncmp(p->uri, "mqtts://", 8) == 0) {
        ssl.enableServerCertAuth = 1;
        ssl.verify = 1;
        opts.ssl = &ssl;
    }
    return MQTTClient_connect(p->client, &opts) == MQTTCLIENT_SUCCESS ? 0 : -1;
}

static int paho_subscribe(void *ctx, const char *topic, int qos)
{
    paho_t *p = (paho_t *)ctx;
    int rc = MQTTClient_subscribe(p->client, topic, qos);
    /* The granted QoS, or 0x80 when the broker refused the subscription. */
    return rc >= 0 && rc <= 2 ? 0 : -1;
}

static int paho_publish(void *ctx, const char *topic, const void *payload, size_t len, int qos,
                        int retain)
{
    paho_t *p = (paho_t *)ctx;
    MQTTClient_deliveryToken token;
    if (MQTTClient_publish(p->client, topic, (int)len, payload, qos, retain, &token) !=
        MQTTCLIENT_SUCCESS)
        return -1;
    if (qos > 0 && MQTTClient_waitForCompletion(p->client, token, 5000) != MQTTCLIENT_SUCCESS)
        return -1;
    return 0;
}

/* The outbox's messages: handed over here, and acknowledged while MQTTClient_receive runs. */
static int paho_send(void *ctx, const char *topic, const void *payload, size_t len)
{
    paho_t *p = (paho_t *)ctx;
    MQTTClient_deliveryToken token;
    if (MQTTClient_publish(p->client, topic, (int)len, payload, 1, 0, &token) !=
        MQTTCLIENT_SUCCESS)
        return -1;
    return token;
}

static int paho_acked(void *ctx, int id)
{
    paho_t *p = (paho_t *)ctx;
    MQTTClient_deliveryToken *pending = NULL;
    int i, waiting = 0;
    if (MQTTClient_getPendingDeliveryTokens(p->client, &pending) != MQTTCLIENT_SUCCESS)
        return 0;
    for (i = 0; pending && pending[i] != -1; i++)
        if (pending[i] == id)
            waiting = 1;
    MQTTClient_free(pending);
    /* A dropped connection forgets what was pending: that's not an acknowledgment. */
    return !waiting && MQTTClient_isConnected(p->client);
}

static void paho_disconnect(void *ctx)
{
    paho_t *p = (paho_t *)ctx;
    if (p->created)
        MQTTClient_disconnect(p->client, 1000);
}

/* ---- The device ---------------------------------------------------------------------------- */

static floor_device_t dev; /* about 7 KB: keep it off the stack */
static volatile sig_atomic_t stop;
static int64_t telemetry_every = 10;

static int64_t now_s(void *user)
{
    (void)user;
    return (int64_t)time(NULL);
}

static const char *env(const char *name, const char *fallback)
{
    const char *v = getenv(name);
    return v && *v ? v : fallback;
}

static void on_command(floor_device_t *d, const floor_command_t *cmd, void *user)
{
    floor_json_value_t v;
    (void)user;
    printf("command %s %.*s\n", cmd->name, (int)cmd->args_len, cmd->args);
    if (strcmp(cmd->name, "relay.set") == 0) {
        int64_t sw = 0;
        int on = 0;
        char result[64];
        if (floor_json_find(cmd->args, cmd->args_len, "switch", &v) != 1 ||
            floor_json_int(&v, &sw) != 0 ||
            floor_json_find(cmd->args, cmd->args_len, "on", &v) != 1 ||
            floor_json_bool(&v, &on) != 0) {
            floor_fail_command(d, cmd->id, "relay.set takes {\"switch\": n, \"on\": true|false}");
            return;
        }
        snprintf(result, sizeof result, "{\"switch\":%lld,\"state\":\"%s\"}", (long long)sw,
                 on ? "on" : "off");
        floor_ack_command(d, cmd->id, result);
    } else if (strcmp(cmd->name, "ping") == 0) {
        floor_ack_command(d, cmd->id, "\"pong\"");
    } else {
        floor_fail_command(d, cmd->id, "unknown command");
    }
}

static void on_config(floor_device_t *d, const floor_desired_t *desired, void *user)
{
    floor_json_value_t v;
    int64_t every;
    char config[256];
    (void)user;
    printf("config v%lld %.*s\n", (long long)desired->version, (int)desired->config_len,
           desired->config);
    if (floor_json_find(desired->config, desired->config_len, "telemetry_interval_s", &v) == 1 &&
        floor_json_int(&v, &every) == 0 && every > 0)
        telemetry_every = every;
    /* Report what now runs: here, everything Floor asked for. */
    if (desired->config_len < sizeof config) {
        memcpy(config, desired->config, desired->config_len);
        config[desired->config_len] = '\0';
        floor_report_state(d, desired->version, config);
    }
}

static void on_ota(floor_device_t *d, const floor_ota_offer_t *offer, void *user)
{
    (void)user;
    if (!offer)
        return;
    printf("update offered: %s %s %s (%lld bytes)\n", offer->kind, offer->target, offer->version,
           (long long)offer->size);
    /* A real device downloads offer->url, checks offer->sha256 (floor_sha256_*) and verifies
     * offer->signature with the key it was built with, installs into its spare partition and
     * reports "installed" after it boots the new image. This example only acts it out. */
    floor_report_ota(d, offer->release, "downloading", 0, NULL, NULL);
    floor_report_ota(d, offer->release, "downloading", 100, NULL, NULL);
    floor_report_ota(d, offer->release, "installing", -1, NULL, NULL);
    floor_report_ota(d, offer->release, "installed", -1, offer->version, NULL);
}

static int64_t now_ms(void *user)
{
    struct timespec t;
    (void)user;
    clock_gettime(CLOCK_REALTIME, &t);
    return (int64_t)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}

/* Milliseconds since power-on, for readings taken before the clock is set. */
static int64_t uptime_ms(void *user)
{
    struct timespec t;
    (void)user;
    clock_gettime(CLOCK_BOOTTIME, &t);
    return (int64_t)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}

/* Memory for the outbox: a file, so the readings outlive a restart of this program. */
static void *outbox_file(const char *path, size_t size)
{
    void *p = MAP_FAILED;
    int fd = open(path, O_RDWR | O_CREAT | O_CLOEXEC, 0600);
    if (fd >= 0) {
        if (ftruncate(fd, (off_t)size) == 0)
            p = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
        close(fd);
    }
    return p == MAP_FAILED ? NULL : p;
}

static void on_signal(int sig)
{
    (void)sig;
    stop = 1;
}

/* One attempt to get online: claim (harmless when it's claimed already with this key), then
 * connect. Returns how long to wait before the next one in ms, or -1 to give up. */
static int64_t get_online(void)
{
    int rc;
    if (dev.status == FLOOR_UNCLAIMED) {
        rc = floor_claim(&dev);
        if (rc != FLOOR_OK) {
            fprintf(stderr, "claim: %s (HTTP %d)\n", floor_strerror(rc), dev.http_status);
            if (rc == FLOOR_ERR_REFUSED || rc == FLOOR_ERR_CONFLICT)
                return -1;
            return floor_retry_delay_ms(&dev);
        }
        printf("claimed %s/%s: %s, key %s\n", dev.opt.project, dev.opt.hardware_id,
               dev.status == FLOOR_ACTIVE ? "active" : "waiting for approval",
               dev.key_fingerprint);
    }
    rc = floor_connect(&dev);
    if (rc == FLOOR_OK) {
        printf("connected as %s; %zu readings wait\n", dev.username,
               floor_outbox_stats(&dev).queued);
        return 0;
    }
    if (rc == FLOOR_ERR_PENDING) {
        printf("waiting for approval: approve %s/%s in Floor\n", dev.opt.project,
               dev.opt.hardware_id);
        return 15000;
    }
    fprintf(stderr, "connect: %s (HTTP %d)\n", floor_strerror(rc), dev.http_status);
    return rc == FLOOR_ERR_REVOKED ? -1 : (int64_t)floor_retry_delay_ms(&dev);
}

int main(void)
{
    const char *project = getenv("FLOOR_PROJECT");
    const char *hardware_id = getenv("FLOOR_HARDWARE_ID");
    const char *run_for = env("FLOOR_RUN_SECONDS", "0");
    char key_path[256], outbox_path[256];
    floor_openssl_key_t key;
    floor_options_t opt;
    paho_t paho;
    int rc, created, failed = 0;
    int64_t started, next_telemetry = 0, next_health = 0, next_try = 0, deadline;
    size_t outbox_size = 1 << 20; /* about 15,000 of this example's readings */
    void *outbox;
    unsigned long n = 0;

    if (!project || !hardware_id) {
        fprintf(stderr, "set FLOOR_PROJECT and FLOOR_HARDWARE_ID\n");
        return 2;
    }
    signal(SIGINT, on_signal);
    signal(SIGTERM, on_signal);
    snprintf(key_path, sizeof key_path, "%s", env("FLOOR_KEY", ""));
    if (!key_path[0])
        snprintf(key_path, sizeof key_path, "./%s.key", hardware_id);
    if (floor_openssl_load_or_create(&key, key_path, &created) != FLOOR_OK) {
        fprintf(stderr, "can't read or make the key at %s\n", key_path);
        return 1;
    }
    printf("%s key %s\n", created ? "made a new" : "using the", key_path);

    memset(&paho, 0, sizeof paho);
    paho.uri = env("FLOOR_MQTT", "tcp://127.0.0.1:1883");
    memset(&opt, 0, sizeof opt);
    opt.url = env("FLOOR_URL", "http://127.0.0.1:8080");
    opt.project = project;
    opt.hardware_id = hardware_id;
    opt.claim_code = getenv("FLOOR_CLAIM_CODE");
    opt.kind = env("FLOOR_KIND", "linux-example");
    opt.firmware_version = "example-" FLOOR_SDK_VERSION;
    opt.transport.ctx = &paho;
    opt.transport.http_post = floor_http_posix_post;
    opt.transport.mqtt_connect = paho_connect;
    opt.transport.mqtt_subscribe = paho_subscribe;
    opt.transport.mqtt_publish = paho_publish;
    opt.transport.mqtt_disconnect = paho_disconnect;
    opt.transport.mqtt_send = paho_send;
    opt.transport.mqtt_acked = paho_acked;
    opt.signer = floor_openssl_signer(&key);
    opt.now = now_s;
    opt.now_ms = now_ms;
    opt.uptime_ms = uptime_ms;
    opt.on_command = on_command;
    opt.on_config = on_config;
    opt.on_ota = on_ota;
    rc = floor_init(&dev, &opt);
    if (rc != FLOOR_OK) {
        fprintf(stderr, "floor_init: %s\n", floor_strerror(rc));
        return 1;
    }

    snprintf(outbox_path, sizeof outbox_path, "%s", env("FLOOR_OUTBOX", ""));
    if (!outbox_path[0])
        snprintf(outbox_path, sizeof outbox_path, "./%s.outbox", hardware_id);
    outbox = outbox_file(outbox_path, outbox_size);
    if (!outbox || floor_outbox_init(&dev, outbox, outbox_size) != FLOOR_OK) {
        fprintf(stderr, "can't keep readings in %s\n", outbox_path);
        return 1;
    }

    started = now_s(NULL);
    deadline = atoi(run_for) > 0 ? started + atoi(run_for) : 0;
    while (!stop && (!deadline || now_s(NULL) < deadline)) {
        char *topic = NULL;
        int topic_len = 0;
        MQTTClient_message *msg = NULL;
        int64_t now = now_s(NULL);

        if (!dev.connected && uptime_ms(NULL) >= next_try) {
            int64_t wait = get_online();
            if (wait < 0) {
                failed = 1;
                break;
            }
            next_try = uptime_ms(NULL) + wait;
        }

        /* Readings are taken online or not: they wait in the outbox until Floor has them. */
        if (now >= next_telemetry) {
            char buf[96];
            floor_jw_t w;
            n++;
            floor_jw_init(&w, buf, sizeof buf);
            floor_jw_double(&w, "temp_c", 20.0 + (double)(n % 50) / 10.0);
            floor_jw_int(&w, "lamps_on", (int64_t)(n % 9));
            floor_jw_finish(&w);
            if (floor_publish_telemetry(&dev, buf) == FLOOR_OK)
                printf("telemetry %s\n", buf);
            next_telemetry = now + telemetry_every;
        }
        if (!dev.connected) {
            struct timespec half = {0, 500 * 1000 * 1000};
            nanosleep(&half, NULL);
            continue;
        }
        if (now >= next_health) {
            char buf[96];
            snprintf(buf, sizeof buf, "{\"uptime_s\":%lld,\"firmware\":\"%s\"}",
                     (long long)(now - started), opt.firmware_version);
            floor_publish_health(&dev, buf);
            next_health = now + 60;
        }

        /* Hear Floor; not for long while the outbox has a backlog to send. */
        rc = MQTTClient_receive(paho.client, &topic, &topic_len, &msg,
                                floor_outbox_stats(&dev).queued ? 20 : 500);
        if (msg) {
            int bad = floor_handle_message(&dev, topic, (const uint8_t *)msg->payload,
                                           (size_t)msg->payloadlen);
            if (bad != FLOOR_OK)
                fprintf(stderr, "dropped a message on %s: %s\n", topic, floor_strerror(bad));
            MQTTClient_freeMessage(&msg);
            MQTTClient_free(topic);
        }
        if (rc == MQTTCLIENT_DISCONNECTED || !MQTTClient_isConnected(paho.client)) {
            fprintf(stderr, "connection lost\n");
            floor_connection_lost(&dev);
        } else if ((rc = floor_tick(&dev)) != FLOOR_OK) {
            fprintf(stderr, "renewing the token: %s\n", floor_strerror(rc));
        }
        if (!dev.connected)
            next_try = uptime_ms(NULL) + floor_retry_delay_ms(&dev);
    }

    floor_disconnect(&dev);
    if (paho.created)
        MQTTClient_destroy(&paho.client);
    floor_openssl_free(&key);
    munmap(outbox, outbox_size);
    printf("stopped\n");
    return failed;
}
