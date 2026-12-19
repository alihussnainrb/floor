/*
 * Unit tests: the SDK against a fake transport, with a real OpenSSL key, checking what it sends
 * to Floor and what it makes of Floor's answers.
 */
#define _POSIX_C_SOURCE 200809L
#include "floor/floor.h"
#include "floor/floor_json.h"
#include "floor_openssl.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include <openssl/core_names.h>
#include <openssl/ec.h>
#include <openssl/evp.h>

static int failures, checks;

#define CHECK(cond)                                                                   \
    do {                                                                              \
        checks++;                                                                     \
        if (!(cond)) {                                                                \
            failures++;                                                               \
            fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #cond); \
        }                                                                             \
    } while (0)
#define CHECK_STR(a, b) CHECK(strcmp((a), (b)) == 0)

/* ---- A fake network ----------------------------------------------------------------------- */

#define MAX_EVENTS 32

typedef struct {
    /* Scripted HTTP answers, used in order. */
    int statuses[8];
    const char *bodies[8];
    int next, answers;
    char last_url[256];
    char last_body[2048];
    /* MQTT calls, as text. */
    char events[MAX_EVENTS][1600];
    int n_events;
    int fail_connect;
} fake_t;

static fake_t net;
static int64_t clock_now = 1794476500;

static int64_t now_fn(void *user)
{
    (void)user;
    return clock_now;
}

static void event(const char *fmt, const char *a, const char *b, const char *c)
{
    if (net.n_events < MAX_EVENTS)
        snprintf(net.events[net.n_events++], sizeof net.events[0], fmt, a, b, c);
}

static int http_post(void *ctx, const char *url, const char *body, size_t body_len, int *status,
                     char *resp, size_t resp_cap)
{
    (void)ctx;
    snprintf(net.last_url, sizeof net.last_url, "%s", url);
    snprintf(net.last_body, sizeof net.last_body, "%.*s", (int)body_len, body);
    if (net.next >= net.answers)
        return -1;
    *status = net.statuses[net.next];
    snprintf(resp, resp_cap, "%s", net.bodies[net.next]);
    net.next++;
    return 0;
}

static int mqtt_connect(void *ctx, const char *client_id, const char *username, const char *password)
{
    (void)ctx;
    event("connect %s %s %s", client_id, username, password);
    return net.fail_connect ? -1 : 0;
}

static int mqtt_subscribe(void *ctx, const char *topic, int qos)
{
    (void)ctx;
    event("sub %s %s%s", topic, qos == 1 ? "1" : "0", "");
    return 0;
}

static int mqtt_publish(void *ctx, const char *topic, const void *payload, size_t len, int qos,
                        int retain)
{
    char body[1400];
    char flags[8];
    (void)ctx;
    snprintf(body, sizeof body, "%.*s", (int)len, (const char *)payload);
    snprintf(flags, sizeof flags, "%d%d", qos, retain);
    event("pub %s %s %s", topic, flags, body);
    return 0;
}

static void mqtt_disconnect(void *ctx)
{
    (void)ctx;
    event("disconnect%s%s%s", "", "", "");
}

static void reset_net(void)
{
    memset(&net, 0, sizeof net);
}

static void answer(int status, const char *body)
{
    net.statuses[net.answers] = status;
    net.bodies[net.answers] = body;
    net.answers++;
}

/* ---- Callbacks ---------------------------------------------------------------------------- */

static int got_commands, got_configs, got_ota, got_ota_null, got_other;
static floor_command_t last_cmd;
static char last_args[256], last_config[256], last_sub[64];
static int64_t last_version;
static char last_url[1100];

static void on_command(floor_device_t *dev, const floor_command_t *cmd, void *user)
{
    (void)dev;
    (void)user;
    got_commands++;
    last_cmd = *cmd;
    snprintf(last_args, sizeof last_args, "%.*s", (int)cmd->args_len, cmd->args);
}

static void on_config(floor_device_t *dev, const floor_desired_t *d, void *user)
{
    (void)dev;
    (void)user;
    got_configs++;
    last_version = d->version;
    snprintf(last_config, sizeof last_config, "%.*s", (int)d->config_len, d->config);
}

static void on_ota(floor_device_t *dev, const floor_ota_offer_t *o, void *user)
{
    (void)dev;
    (void)user;
    if (!o) {
        got_ota_null++;
        return;
    }
    got_ota++;
    snprintf(last_url, sizeof last_url, "%s", o->url);
}

static void on_message(floor_device_t *dev, const char *sub, const uint8_t *p, size_t n, void *u)
{
    (void)dev;
    (void)p;
    (void)n;
    (void)u;
    got_other++;
    snprintf(last_sub, sizeof last_sub, "%s", sub);
}

/* ---- Helpers ------------------------------------------------------------------------------ */

static int b64url_decode(const char *in, size_t len, uint8_t *out, size_t cap)
{
    size_t i, n = 0;
    uint32_t acc = 0;
    int bits = 0;
    for (i = 0; i < len; i++) {
        char c = in[i];
        int v;
        if (c >= 'A' && c <= 'Z') v = c - 'A';
        else if (c >= 'a' && c <= 'z') v = c - 'a' + 26;
        else if (c >= '0' && c <= '9') v = c - '0' + 52;
        else if (c == '-') v = 62;
        else if (c == '_') v = 63;
        else return -1;
        acc = (acc << 6) | (uint32_t)v;
        bits += 6;
        if (bits >= 8) {
            bits -= 8;
            if (n >= cap)
                return -1;
            out[n++] = (uint8_t)(acc >> bits);
        }
    }
    return (int)n;
}

/* Verify an ES256 JWT with the key, the way Floor does. */
static int verify_jwt(const char *jwt, floor_openssl_key_t *key, char *payload, size_t cap)
{
    const char *dot1 = strchr(jwt, '.'), *dot2;
    uint8_t rs[64], der[80], *dp = der;
    int n, ok;
    ECDSA_SIG *sig;
    BIGNUM *r, *s;
    EVP_MD_CTX *md;
    if (!dot1 || !(dot2 = strchr(dot1 + 1, '.')))
        return 0;
    n = b64url_decode(dot1 + 1, (size_t)(dot2 - dot1 - 1), (uint8_t *)payload, cap - 1);
    if (n < 0)
        return 0;
    payload[n] = '\0';
    if (b64url_decode(dot2 + 1, strlen(dot2 + 1), rs, sizeof rs) != 64)
        return 0;
    sig = ECDSA_SIG_new();
    r = BN_bin2bn(rs, 32, NULL);
    s = BN_bin2bn(rs + 32, 32, NULL);
    ECDSA_SIG_set0(sig, r, s);
    n = i2d_ECDSA_SIG(sig, &dp);
    ECDSA_SIG_free(sig);
    md = EVP_MD_CTX_new();
    ok = EVP_DigestVerifyInit(md, NULL, EVP_sha256(), NULL, (EVP_PKEY *)key->pkey) == 1 &&
         EVP_DigestVerify(md, der, (size_t)n, (const uint8_t *)jwt, (size_t)(dot2 - jwt)) == 1;
    EVP_MD_CTX_free(md);
    return ok;
}

static const char *find_event(const char *prefix)
{
    int i;
    for (i = 0; i < net.n_events; i++)
        if (strncmp(net.events[i], prefix, strlen(prefix)) == 0)
            return net.events[i];
    return NULL;
}

static floor_openssl_key_t key;
static floor_device_t dev;
static const char *const extra[] = {"app/display", NULL};

static floor_options_t options(void)
{
    floor_options_t o;
    memset(&o, 0, sizeof o);
    o.url = "https://floor.test";
    o.project = "sl";
    o.hardware_id = "SL-GW-0142";
    o.claim_code = "K4M7-77Q2-X9AB";
    o.kind = "sl-gateway";
    o.firmware_version = "3.0.11";
    o.subscribe = extra;
    o.transport.http_post = http_post;
    o.transport.mqtt_connect = mqtt_connect;
    o.transport.mqtt_subscribe = mqtt_subscribe;
    o.transport.mqtt_publish = mqtt_publish;
    o.transport.mqtt_disconnect = mqtt_disconnect;
    o.signer = floor_openssl_signer(&key);
    o.now = now_fn;
    o.on_command = on_command;
    o.on_config = on_config;
    o.on_ota = on_ota;
    o.on_message = on_message;
    return o;
}

static const char TOKEN_OK[] =
    "{\"access_token\":\"eyJ.tok.en1\",\"token_type\":\"Bearer\",\"expires_in\":3600,"
    "\"mqtt_username\":\"sl:SL-GW-0142\",\"mqtt_topics\":\"sl/SL-GW-0142/#\","
    "\"media_path\":\"sl/SL-GW-0142\"}";

/* ---- Tests -------------------------------------------------------------------------------- */

static void test_helpers(void)
{
    static const uint8_t abc_sha[32] = {
        0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23,
        0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad};
    static const uint8_t million_a[32] = {
        0xcd, 0xc7, 0x6e, 0x5c, 0x99, 0x14, 0xfb, 0x92, 0x81, 0xa1, 0xc7, 0xe2, 0x84, 0xd7, 0x3e, 0x67,
        0xf1, 0x80, 0x9a, 0x48, 0xa4, 0x97, 0x20, 0x0e, 0x04, 0x6d, 0x39, 0xcc, 0xc7, 0x11, 0x2c, 0xd0};
    floor_sha256_t s;
    uint8_t out[32], a[1000], der[72], rs[64];
    char b[16];
    int i;

    floor_sha256_init(&s);
    floor_sha256_update(&s, "abc", 3);
    floor_sha256_final(&s, out);
    CHECK(memcmp(out, abc_sha, 32) == 0);
    memset(a, 'a', sizeof a);
    floor_sha256_init(&s);
    for (i = 0; i < 1000; i++)
        floor_sha256_update(&s, a, sizeof a);
    floor_sha256_final(&s, out);
    CHECK(memcmp(out, million_a, 32) == 0);

    CHECK(floor_base64url((const uint8_t *)"f", 1, b, sizeof b) == 2 && strcmp(b, "Zg") == 0);
    CHECK(floor_base64url((const uint8_t *)"fo", 2, b, sizeof b) == 3 && strcmp(b, "Zm8") == 0);
    CHECK(floor_base64url((const uint8_t *)"foo", 3, b, sizeof b) == 4 && strcmp(b, "Zm9v") == 0);
    CHECK(floor_base64url((const uint8_t *)"\xfb\xff", 2, b, sizeof b) == 3 && strcmp(b, "-_8") == 0);
    CHECK(floor_base64url((const uint8_t *)"foo", 3, b, 4) == -1);

    /* DER with a sign byte on R and a short S. */
    memset(der, 0, sizeof der);
    der[0] = 0x30; der[1] = 0x25; der[2] = 0x02; der[3] = 0x21; der[4] = 0x00; der[5] = 0x80;
    der[36] = 0x01;
    der[37] = 0x02; der[38] = 0x01; der[39] = 0x07;
    CHECK(floor_der_to_raw(der, 40, rs) == FLOOR_OK);
    CHECK(rs[0] == 0x80 && rs[31] == 0x01 && rs[32] == 0 && rs[63] == 0x07);
    CHECK(floor_der_to_raw(der, 5, rs) != FLOOR_OK);

    CHECK(floor_valid_hardware_id("SL-GW-0142"));
    CHECK(floor_valid_hardware_id("jetson.gate_2"));
    CHECK(!floor_valid_hardware_id(""));
    CHECK(!floor_valid_hardware_id("-x"));
    CHECK(!floor_valid_hardware_id("a/b"));
    CHECK(!floor_valid_hardware_id("a b"));
    CHECK(!floor_valid_hardware_id("a#"));
}

static void test_json(void)
{
    const char *j = " { \"a\" : 1, \"s\":\"x\\\"y\\u00e9\\ud83d\\ude00\\n\", \"o\": {\"a\": [1,{\"b\":2}], \"t\":true},"
                    "\"n\":null, \"d\": -2.5e1, \"f\": false, \"big\": 3.0 } ";
    floor_json_value_t v;
    char s[32];
    int64_t i;
    double d;
    int bl;
    CHECK(floor_json_find(j, strlen(j), "a", &v) == 1 && floor_json_int(&v, &i) == 0 && i == 1);
    CHECK(floor_json_find(j, strlen(j), "s", &v) == 1 && floor_json_string(&v, s, sizeof s) == 0);
    CHECK_STR(s, "x\"y\xc3\xa9\xf0\x9f\x98\x80\n");
    CHECK(floor_json_find(j, strlen(j), "o", &v) == 1 && v.type == FLOOR_JSON_OBJECT);
    CHECK(floor_json_find(v.start, v.len, "t", &v) == 1 && floor_json_bool(&v, &bl) == 0 && bl);
    CHECK(floor_json_find(j, strlen(j), "b", &v) == 0); /* nested keys aren't top-level */
    CHECK(floor_json_find(j, strlen(j), "n", &v) == 1 && v.type == FLOOR_JSON_NULL);
    CHECK(floor_json_find(j, strlen(j), "d", &v) == 1 && floor_json_double(&v, &d) == 0 && d == -25.0);
    CHECK(floor_json_int(&v, &i) == 0 && i == -25);
    CHECK(floor_json_find(j, strlen(j), "f", &v) == 1 && floor_json_bool(&v, &bl) == 0 && !bl);
    CHECK(floor_json_find(j, strlen(j), "big", &v) == 1 && floor_json_int(&v, &i) == 0 && i == 3);
    CHECK(floor_json_find(j, strlen(j), "missing", &v) == 0);
    CHECK(floor_json_find("[1]", 3, "a", &v) == -1);
    CHECK(floor_json_find("{\"a\":", 5, "a", &v) == -1);
    CHECK(floor_json_find("{\"a\":1", 6, "b", &v) == -1);
    CHECK(floor_json_find("{}", 2, "a", &v) == 0);
    CHECK(floor_json_find("{\"s\":\"abc\"}", 11, "s", &v) == 1 &&
          floor_json_string(&v, s, 3) == -1); /* doesn't fit */

    {
        char buf[128];
        floor_jw_t w;
        floor_jw_init(&w, buf, sizeof buf);
        floor_jw_str(&w, "q", "a\"b\\c\n\x01");
        floor_jw_int(&w, "i", -42);
        floor_jw_double(&w, "d", 21.5);
        floor_jw_object(&w, "o");
        floor_jw_bool(&w, "t", 1);
        floor_jw_null(&w, "n");
        floor_jw_end(&w);
        floor_jw_raw(&w, "r", "[1,2]", 5);
        floor_jw_str(&w, "z", NULL);
        CHECK(floor_jw_finish(&w) > 0);
        CHECK_STR(buf, "{\"q\":\"a\\\"b\\\\c\\n\\u0001\",\"i\":-42,\"d\":21.5,\"o\":{\"t\":true,\"n\":null},"
                       "\"r\":[1,2],\"z\":null}");
        floor_jw_init(&w, buf, 8);
        floor_jw_str(&w, "long", "value");
        CHECK(floor_jw_finish(&w) == FLOOR_ERR_TOO_BIG);
        CHECK(buf[0] == '\0');
    }
}

static void test_init(void)
{
    floor_options_t o = options();
    CHECK(floor_init(&dev, &o) == FLOOR_OK);
    o.hardware_id = "bad id";
    CHECK(floor_init(&dev, &o) == FLOOR_ERR_ARG);
    o = options();
    o.url = "https://floor.test/";
    CHECK(floor_init(&dev, &o) == FLOOR_ERR_ARG);
    o = options();
    o.transport.mqtt_publish = NULL;
    CHECK(floor_init(&dev, &o) == FLOOR_ERR_ARG);
}

static void test_claim(void)
{
    floor_options_t o = options();
    floor_json_value_t v, pk;
    uint8_t xy[64], got[40];
    char s[64];
    reset_net();
    floor_init(&dev, &o);
    answer(200, "{\"device_id\":\"0192-dev\",\"status\":\"active\",\"key_fingerprint\":\"3B:91\",\"group\":null}");
    CHECK(floor_claim(&dev) == FLOOR_OK);
    CHECK(dev.status == FLOOR_ACTIVE);
    CHECK_STR(dev.device_id, "0192-dev");
    CHECK_STR(dev.key_fingerprint, "3B:91");
    CHECK_STR(net.last_url, "https://floor.test/v1/devices/claim");

    /* The body names the device and carries its public key. */
    CHECK(floor_json_find(net.last_body, strlen(net.last_body), "project", &v) == 1 &&
          floor_json_string(&v, s, sizeof s) == 0 && strcmp(s, "sl") == 0);
    CHECK(floor_json_find(net.last_body, strlen(net.last_body), "hardware_id", &v) == 1 &&
          floor_json_string(&v, s, sizeof s) == 0 && strcmp(s, "SL-GW-0142") == 0);
    CHECK(floor_json_find(net.last_body, strlen(net.last_body), "claim_code", &v) == 1 &&
          floor_json_string(&v, s, sizeof s) == 0 && strcmp(s, "K4M7-77Q2-X9AB") == 0);
    CHECK(floor_json_find(net.last_body, strlen(net.last_body), "kind", &v) == 1);
    CHECK(floor_json_find(net.last_body, strlen(net.last_body), "certificate_chain", &v) == 0);
    CHECK(floor_json_find(net.last_body, strlen(net.last_body), "public_key", &pk) == 1);
    floor_openssl_signer(&key).public_key(&key, xy);
    CHECK(floor_json_find(pk.start, pk.len, "crv", &v) == 1 &&
          floor_json_string(&v, s, sizeof s) == 0 && strcmp(s, "P-256") == 0);
    CHECK(floor_json_find(pk.start, pk.len, "x", &v) == 1 &&
          b64url_decode(v.start, v.len, got, sizeof got) == 32 && memcmp(got, xy, 32) == 0);
    CHECK(floor_json_find(pk.start, pk.len, "y", &v) == 1 &&
          b64url_decode(v.start, v.len, got, sizeof got) == 32 && memcmp(got, xy + 32, 32) == 0);

    CHECK_STR(dev.org, ""); /* "org" missing (an older floord) */
    answer(200, "{\"device_id\":\"0192-dev\",\"status\":\"active\",\"key_fingerprint\":\"3B\",\"org\":\"acme\"}");
    CHECK(floor_claim(&dev) == FLOOR_OK);
    CHECK_STR(dev.org, "acme");
    answer(200, "{\"device_id\":\"0192-dev\",\"status\":\"pending\",\"key_fingerprint\":\"3B\",\"org\":null}");
    CHECK(floor_claim(&dev) == FLOOR_OK && dev.status == FLOOR_PENDING);
    CHECK_STR(dev.org, "");
    answer(403, "{\"error\":{\"code\":\"forbidden\",\"message\":\"rejected\"}}");
    CHECK(floor_claim(&dev) == FLOOR_ERR_REFUSED);
    answer(409, "{\"error\":{\"code\":\"conflict\",\"message\":\"different key\"}}");
    CHECK(floor_claim(&dev) == FLOOR_ERR_CONFLICT);
    answer(429, "{}");
    CHECK(floor_claim(&dev) == FLOOR_ERR_HTTP && dev.http_status == 429);
    CHECK(floor_claim(&dev) == FLOOR_ERR_TRANSPORT); /* no answer left */
}

static void test_token(void)
{
    floor_options_t o = options();
    floor_json_value_t v;
    char assertion[600], payload[400], s[128];
    int64_t iat = 0, exp = 0;
    reset_net();
    floor_init(&dev, &o);
    answer(200, TOKEN_OK);
    CHECK(floor_fetch_token(&dev) == FLOOR_OK);
    CHECK_STR(net.last_url, "https://floor.test/v1/devices/token");
    CHECK_STR(dev.token, "eyJ.tok.en1");
    CHECK_STR(dev.username, "sl:SL-GW-0142");
    CHECK(dev.token_expires_at == clock_now + 3600);
    CHECK(dev.status == FLOOR_ACTIVE);

    /* The assertion is an ES256 JWT that Floor can check with the device's public key. */
    CHECK(floor_json_find(net.last_body, strlen(net.last_body), "assertion", &v) == 1 &&
          floor_json_string(&v, assertion, sizeof assertion) == 0);
    CHECK(strncmp(assertion, "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCJ9.", 37) == 0);
    CHECK(verify_jwt(assertion, &key, payload, sizeof payload));
    CHECK(floor_json_find(payload, strlen(payload), "iss", &v) == 1 &&
          floor_json_string(&v, s, sizeof s) == 0 && strcmp(s, "sl/SL-GW-0142") == 0);
    CHECK(floor_json_find(payload, strlen(payload), "aud", &v) == 1 &&
          floor_json_string(&v, s, sizeof s) == 0 &&
          strcmp(s, "https://floor.test/v1/devices/token") == 0);
    CHECK(floor_json_find(payload, strlen(payload), "iat", &v) == 1 && floor_json_int(&v, &iat) == 0);
    CHECK(floor_json_find(payload, strlen(payload), "exp", &v) == 1 && floor_json_int(&v, &exp) == 0);
    CHECK(iat == clock_now && exp - iat == 120);
    CHECK(floor_json_find(net.last_body, strlen(net.last_body), "firmware_version", &v) == 1);

    answer(403, "{\"error\":{\"code\":\"forbidden\",\"message\":\"this device is waiting for approval\"}}");
    CHECK(floor_fetch_token(&dev) == FLOOR_ERR_PENDING && dev.status == FLOOR_PENDING);
    CHECK_STR(dev.token, "eyJ.tok.en1"); /* the old token stays */
    answer(403, "{\"error\":{\"code\":\"forbidden\",\"message\":\"this device was revoked; it must claim again\"}}");
    CHECK(floor_fetch_token(&dev) == FLOOR_ERR_REVOKED);
    answer(401, "{\"error\":{\"code\":\"unauthorized\",\"message\":\"unauthorized\"}}");
    CHECK(floor_fetch_token(&dev) == FLOOR_ERR_UNAUTHORIZED);
    answer(200, "{\"token_type\":\"Bearer\"}");
    CHECK(floor_fetch_token(&dev) == FLOOR_ERR_PROTOCOL);
}

static void test_connect_and_messages(void)
{
    floor_options_t o = options();
    const char *e;
    char topic[64];
    reset_net();
    got_commands = got_configs = got_ota = got_ota_null = got_other = 0;
    floor_init(&dev, &o);
    CHECK(floor_publish_telemetry(&dev, "{}") == FLOOR_ERR_STATE);
    answer(200, TOKEN_OK);
    CHECK(floor_connect(&dev) == FLOOR_OK);
    CHECK_STR(net.events[0], "connect sl:SL-GW-0142 sl:SL-GW-0142 eyJ.tok.en1");
    CHECK_STR(net.events[1], "sub sl/SL-GW-0142/cmd 1");
    CHECK_STR(net.events[2], "sub sl/SL-GW-0142/config 1");
    CHECK_STR(net.events[3], "sub sl/SL-GW-0142/ota 1");
    CHECK_STR(net.events[4], "sub sl/SL-GW-0142/app/display 1");

    /* Telemetry and health go to the device's own topics at QoS 0. */
    CHECK(floor_publish_telemetry(&dev, "{\"temp_c\":21.5}") == FLOOR_OK);
    CHECK_STR(net.events[5], "pub sl/SL-GW-0142/telemetry 00 {\"temp_c\":21.5}");
    CHECK(floor_publish_health(&dev, "{\"uptime_s\":5}") == FLOOR_OK);
    CHECK_STR(net.events[6], "pub sl/SL-GW-0142/health 00 {\"uptime_s\":5}");

    /* A command reaches on_command; the answer goes to cmd/ack. */
    {
        const char *cmd = "{\"id\":\"01a1\",\"name\":\"relay.set\",\"args\":{\"switch\":3,\"on\":true},"
                          "\"sent_at\":1794476490,\"expires_at\":1794476520}";
        CHECK(floor_handle_message(&dev, "sl/SL-GW-0142/cmd", (const uint8_t *)cmd, strlen(cmd)) == FLOOR_OK);
        CHECK(got_commands == 1);
        CHECK_STR(last_cmd.id, "01a1");
        CHECK_STR(last_cmd.name, "relay.set");
        CHECK_STR(last_args, "{\"switch\":3,\"on\":true}");
        CHECK(last_cmd.expires_at == 1794476520);
        CHECK(floor_ack_command(&dev, last_cmd.id, "{\"state\":\"on\"}") == FLOOR_OK);
        CHECK_STR(net.events[7], "pub sl/SL-GW-0142/cmd/ack 10 {\"id\":\"01a1\",\"ok\":true,\"result\":{\"state\":\"on\"}}");
        CHECK(floor_fail_command(&dev, "01a2", "switch 3 not answering") == FLOOR_OK);
        CHECK_STR(net.events[8], "pub sl/SL-GW-0142/cmd/ack 10 {\"id\":\"01a2\",\"ok\":false,\"error\":\"switch 3 not answering\"}");
    }
    /* A command past expires_at is dropped. */
    {
        const char *cmd = "{\"id\":\"old\",\"name\":\"x\",\"sent_at\":1,\"expires_at\":2}";
        floor_handle_message(&dev, "sl/SL-GW-0142/cmd", (const uint8_t *)cmd, strlen(cmd));
        CHECK(got_commands == 1);
    }
    /* A command without args gets null. */
    {
        const char *cmd = "{\"id\":\"n\",\"name\":\"reboot\"}";
        floor_handle_message(&dev, "sl/SL-GW-0142/cmd", (const uint8_t *)cmd, strlen(cmd));
        CHECK(got_commands == 2 && strcmp(last_args, "null") == 0);
    }
    /* Desired config, and the reported state. */
    {
        const char *cfg = "{\"version\":14,\"config\":{\"telemetry_interval_s\":60}}";
        floor_handle_message(&dev, "sl/SL-GW-0142/config", (const uint8_t *)cfg, strlen(cfg));
        CHECK(got_configs == 1 && last_version == 14);
        CHECK_STR(last_config, "{\"telemetry_interval_s\":60}");
        CHECK(floor_report_state(&dev, 14, last_config) == FLOOR_OK);
        CHECK_STR(net.events[9], "pub sl/SL-GW-0142/state 11 {\"version\":14,\"config\":{\"telemetry_interval_s\":60}}");
    }
    /* Release offers, and an offer cleared. */
    {
        const char *offer = "{\"release\":\"01r\",\"target\":\"sl-gateway\",\"kind\":\"firmware\","
                            "\"version\":\"3.0.12\",\"url\":\"https://blob.test/x?a=1&b=2\","
                            "\"sha256\":\"7c41\",\"size\":1268736,\"signature\":\"MEUCIQ\","
                            "\"key\":\"sl-fw-2026\",\"offered_at\":1794479000}";
        floor_handle_message(&dev, "sl/SL-GW-0142/ota", (const uint8_t *)offer, strlen(offer));
        CHECK(got_ota == 1);
        CHECK_STR(last_url, "https://blob.test/x?a=1&b=2");
        CHECK(dev.ota.size == 1268736);
        CHECK_STR(dev.ota.version, "3.0.12");
        CHECK_STR(dev.ota.sha256, "7c41");
        floor_handle_message(&dev, "sl/SL-GW-0142/ota", (const uint8_t *)"", 0);
        CHECK(got_ota_null == 1);
        CHECK(floor_report_ota(&dev, "01r", "downloading", 40, NULL, NULL) == FLOOR_OK);
        CHECK_STR(net.events[10], "pub sl/SL-GW-0142/ota/status 10 {\"release\":\"01r\",\"state\":\"downloading\",\"progress\":40}");
        CHECK(floor_report_ota(&dev, "01r", "installed", -1, "3.0.12", NULL) == FLOOR_OK);
        CHECK_STR(net.events[11], "pub sl/SL-GW-0142/ota/status 10 {\"release\":\"01r\",\"state\":\"installed\",\"version\":\"3.0.12\"}");
    }
    /* Other subtopics go to on_message; other devices' topics are ignored. */
    floor_handle_message(&dev, "sl/SL-GW-0142/app/display", (const uint8_t *)"hi", 2);
    CHECK(got_other == 1 && strcmp(last_sub, "app/display") == 0);
    floor_handle_message(&dev, "sl/SL-GW-01420/cmd", (const uint8_t *)"{}", 2);
    floor_handle_message(&dev, "sl/OTHER/cmd", (const uint8_t *)"{\"id\":\"x\"}", 10);
    floor_handle_message(&dev, "slx/SL-GW-0142/cmd", (const uint8_t *)"{\"id\":\"x\"}", 10);
    CHECK(got_commands == 2 && got_other == 1);

    /* An hour later: tick fetches a new token and connects again with it. */
    CHECK(floor_tick(&dev) == FLOOR_OK);
    net.n_events = 0;
    clock_now += 3600 - 299;
    answer(200, "{\"access_token\":\"eyJ.tok.en2\",\"expires_in\":3600,\"mqtt_username\":\"sl:SL-GW-0142\"}");
    CHECK(floor_tick(&dev) == FLOOR_OK);
    CHECK(net.n_events >= 2);
    CHECK_STR(net.events[0], "disconnect");
    CHECK_STR(net.events[1], "connect sl:SL-GW-0142 sl:SL-GW-0142 eyJ.tok.en2");
    snprintf(topic, sizeof topic, "sub sl/SL-GW-0142/cmd");
    e = find_event(topic);
    CHECK(e != NULL);
    CHECK(dev.token_expires_at == clock_now + 3600);

    /* A failed connect leaves it disconnected. */
    floor_disconnect(&dev);
    net.fail_connect = 1;
    CHECK(floor_connect(&dev) == FLOOR_ERR_TRANSPORT);
    CHECK(floor_publish_telemetry(&dev, "{}") == FLOOR_ERR_STATE);
}

static void test_buffers(void)
{
    floor_options_t o = options();
    static char long_cmd[600];
    floor_init(&dev, &o);
    reset_net();
    answer(200, TOKEN_OK);
    floor_connect(&dev);
    /* A result too big for FLOOR_REQ_MAX is refused, not cut. */
    memset(long_cmd, 'x', sizeof long_cmd - 1);
    long_cmd[0] = '"';
    long_cmd[sizeof long_cmd - 2] = '"';
    {
        static char big[FLOOR_REQ_MAX + 10];
        memset(big, '1', sizeof big - 1);
        CHECK(floor_ack_command(&dev, "id", big) == FLOOR_ERR_TOO_BIG);
    }
    CHECK(floor_ack_command(&dev, "id", long_cmd) == FLOOR_OK);
}

static int rings;
static floor_connect_ring_t last_ring;
static void on_ring(floor_device_t *d, const floor_connect_ring_t *r, void *u)
{
    (void)d;
    (void)u;
    rings++;
    last_ring = *r;
}

static void test_outbox(void)
{
    floor_options_t o = options();
    static char box[200];
    floor_outbox_stats_t st;
    const char *e;
    reset_net();
    floor_init(&dev, &o);
    CHECK(floor_outbox_init(&dev, box, sizeof box) == FLOOR_OK);

    /* Offline: kept, stamped with ts in ms; its own ts kept as it is. */
    CHECK(floor_publish_telemetry(&dev, "{\"t\":1}") == FLOOR_OK);
    CHECK(floor_publish_telemetry(&dev, "{\"t\":2,\"ts\":1794476400}") == FLOOR_OK);
    CHECK(floor_publish_telemetry(&dev, " {} ") == FLOOR_OK);
    CHECK(floor_publish_telemetry(&dev, "[1]") == FLOOR_ERR_ARG);
    st = floor_outbox_stats(&dev);
    CHECK(st.queued == 3 && st.dropped_full == 0);

    /* Full: the oldest goes. */
    clock_now += 1;
    {
        int i;
        for (i = 0; i < 6; i++)
            floor_publish_telemetry(&dev, "{\"pad\":\"xxxxxxxxxxxxxxxxxxxx\"}");
    }
    st = floor_outbox_stats(&dev);
    CHECK(st.dropped_full > 0);
    CHECK(st.queued_bytes <= sizeof box - 1);

    /* Connected: nothing goes before the random 0-3 s pause, then one batch per tick's turn. */
    answer(200, TOKEN_OK);
    CHECK(floor_connect(&dev) == FLOOR_OK);
    CHECK(dev.flush_after >= clock_now && dev.flush_after <= clock_now + 3);
    clock_now = dev.flush_after;
    net.n_events = 0;
    CHECK(floor_tick(&dev) == FLOOR_OK);
    e = find_event("pub sl/SL-GW-0142/telemetry/batch 10 [");
    CHECK(e != NULL);
    CHECK(e && e[strlen(e) - 1] == ']');
    st = floor_outbox_stats(&dev);
    CHECK(st.queued == 0 && st.sent > 0);
    /* The buffer is still well-formed for more. */
    net.n_events = 0;
    dev.connected = 0;
    CHECK(floor_publish_telemetry(&dev, "{\"t\":9}") == FLOOR_OK);
    dev.connected = 1;
    floor_outbox_flush(&dev, 1);
    e = find_event("pub sl/SL-GW-0142/telemetry/batch 10 ");
    CHECK(e && strstr(e, "[{\"t\":9,\"ts\":") != NULL);

    /* Online with nothing waiting: straight out, stamped. */
    net.n_events = 0;
    CHECK(floor_publish_telemetry(&dev, "{\"t\":3}") == FLOOR_OK);
    e = find_event("pub sl/SL-GW-0142/telemetry 00 ");
    CHECK(e && strstr(e, "{\"t\":3,\"ts\":") != NULL);

    /* Readings older than FLOOR_OUTBOX_MAX_AGE are dropped, not sent. */
    dev.connected = 0;
    CHECK(floor_publish_telemetry(&dev, "{\"t\":4,\"ts\":1000}") == FLOOR_OK);
    dev.connected = 1;
    net.n_events = 0;
    CHECK(floor_outbox_flush(&dev, 4) == 0);
    CHECK(floor_outbox_stats(&dev).dropped_old == 1);
    CHECK(find_event("pub ") == NULL);
}

static void test_retry_and_renewal(void)
{
    floor_options_t o = options();
    uint32_t d;
    int i, differ = 0;
    reset_net();
    floor_init(&dev, &o);
    /* Failed connects back off from about 1 s to 60 s, between half and all of it. */
    net.fail_connect = 1;
    answer(200, TOKEN_OK);
    for (i = 1; i <= 10; i++) {
        uint32_t full = 1000u << (i - 1 > 6 ? 6 : i - 1);
        if (full > 60000u)
            full = 60000u;
        CHECK(floor_connect(&dev) == FLOOR_ERR_TRANSPORT);
        d = floor_retry_delay_ms(&dev);
        CHECK(d >= full / 2 && d <= full);
    }
    /* The token renews 5-15 minutes before it ends. */
    CHECK(dev.renew_at >= dev.token_expires_at - 900 && dev.renew_at <= dev.token_expires_at - 300);
    /* A connection that was up and dropped: back within 5 s, at different times. */
    net.fail_connect = 0;
    for (i = 0; i < 20; i++) {
        CHECK(floor_connect(&dev) == FLOOR_OK);
        floor_connection_lost(&dev);
        d = floor_retry_delay_ms(&dev);
        CHECK(d <= 5000);
        if (d != floor_retry_delay_ms(&dev))
            differ = 1;
    }
    CHECK(differ);
}

static void test_connect_ring(void)
{
    floor_options_t o = options();
    const char *ring = "{\"session\":\"01a2\",\"ticket\":\"flx_abc\","
                       "\"url\":\"https://floor.test/v1/connect/agent\",\"kind\":\"shell\","
                       "\"cols\":120,\"rows\":32,\"expires_at\":\"2026-12-18T07:36:00Z\"}";
    reset_net();
    rings = 0;
    /* Without on_connect_ring: no subscription, and a ring is just another message. */
    floor_init(&dev, &o);
    answer(200, TOKEN_OK);
    floor_connect(&dev);
    CHECK(find_event("sub sl/SL-GW-0142/connect/ring") == NULL);
    o.on_connect_ring = on_ring;
    reset_net();
    floor_init(&dev, &o);
    answer(200, TOKEN_OK);
    floor_connect(&dev);
    CHECK(find_event("sub sl/SL-GW-0142/connect/ring 1") != NULL);
    CHECK(floor_handle_message(&dev, "sl/SL-GW-0142/connect/ring", (const uint8_t *)ring,
                               strlen(ring)) == FLOOR_OK);
    CHECK(rings == 1);
    CHECK_STR(last_ring.session, "01a2");
    CHECK_STR(last_ring.ticket, "flx_abc");
    CHECK_STR(last_ring.url, "https://floor.test/v1/connect/agent");
    CHECK(last_ring.cols == 120 && last_ring.rows == 32);
    CHECK(floor_handle_message(&dev, "sl/SL-GW-0142/connect/ring", (const uint8_t *)"{}", 2) ==
          FLOOR_ERR_PROTOCOL);
    CHECK(rings == 1);
}

int main(void)
{
    char path[] = "/tmp/floor-test-key-XXXXXX";
    int fd = mkstemp(path), created = 0;
    if (fd < 0)
        return 2;
    close(fd);
    unlink(path);
    if (floor_openssl_load_or_create(&key, path, &created) != FLOOR_OK || !created) {
        fprintf(stderr, "can't make a key\n");
        return 2;
    }
    {
        /* Loading the saved key gives the same public key. */
        floor_openssl_key_t again;
        uint8_t a[64], b[64];
        CHECK(floor_openssl_load_or_create(&again, path, &created) == FLOOR_OK && !created);
        floor_openssl_signer(&key).public_key(&key, a);
        floor_openssl_signer(&again).public_key(&again, b);
        CHECK(memcmp(a, b, 64) == 0);
        floor_openssl_free(&again);
    }
    unlink(path);

    test_helpers();
    test_json();
    test_init();
    test_claim();
    test_token();
    test_connect_and_messages();
    test_buffers();
    test_outbox();
    test_retry_and_renewal();
    test_connect_ring();

    floor_openssl_free(&key);
    printf("%d checks, %d failed\n", checks, failures);
    return failures ? 1 : 0;
}
