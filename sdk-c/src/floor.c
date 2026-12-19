#include "floor/floor.h"
#include "floor/floor_json.h"

#include <stdio.h>
#include <string.h>

/* Renew the token this long before it ends, plus a random part up to RENEW_SPREAD, so a fleet
 * that connected together doesn't renew together. */
#define RENEW_BEFORE 300
#define RENEW_SPREAD 600
/* After a connection that was up drops, come back within this (ms). */
#define RECONNECT_SPREAD_MS 5000u
#define BACKOFF_MIN_MS 1000u
#define BACKOFF_MAX_MS 60000u
/* Wait up to this after connecting before sending the backlog (s). */
#define FLUSH_SPREAD 3
/* Assertions live two minutes (Floor takes at most five). */
#define ASSERTION_LIFETIME 120

static int build_url(floor_device_t *dev, const char *path)
{
    int n = snprintf(dev->url_buf, sizeof dev->url_buf, "%s%s", dev->opt.url, path);
    return (n < 0 || (size_t)n >= sizeof dev->url_buf) ? FLOOR_ERR_TOO_BIG : FLOOR_OK;
}

static int build_topic(floor_device_t *dev, const char *subtopic)
{
    int n = snprintf(dev->topic, sizeof dev->topic, "%s/%s/%s", dev->opt.project,
                     dev->opt.hardware_id, subtopic);
    return (n < 0 || (size_t)n >= sizeof dev->topic) ? FLOOR_ERR_TOO_BIG : FLOOR_OK;
}

/* A small PRNG for jitter: seeded from the hardware ID, so devices differ. */
static uint32_t next_random(floor_device_t *dev)
{
    uint32_t x = dev->seed ? dev->seed : 0x9e3779b9u;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    dev->seed = x;
    return x;
}

int floor_init(floor_device_t *dev, const floor_options_t *opt)
{
    const floor_transport_t *t;
    size_t url_len;
    int n;
    if (!dev || !opt)
        return FLOOR_ERR_ARG;
    memset(dev, 0, sizeof *dev);
    t = &opt->transport;
    if (!opt->url || !opt->project || !opt->project[0] || !opt->now ||
        !floor_valid_hardware_id(opt->hardware_id) || !t->http_post || !t->mqtt_connect ||
        !t->mqtt_subscribe || !t->mqtt_publish || !t->mqtt_disconnect ||
        !opt->signer.public_key || !opt->signer.sign_digest)
        return FLOOR_ERR_ARG;
    url_len = strlen(opt->url);
    if (url_len == 0 || opt->url[url_len - 1] == '/')
        return FLOOR_ERR_ARG;
    dev->opt = *opt;
    {
        /* FNV-1a of the hardware ID and the clock. */
        const char *c;
        uint32_t h = 2166136261u;
        for (c = opt->hardware_id; *c; c++)
            h = (h ^ (uint8_t)*c) * 16777619u;
        h ^= (uint32_t)opt->now(opt->user);
        dev->seed = h ? h : 1;
    }
    n = snprintf(dev->username, sizeof dev->username, "%s:%s", opt->project, opt->hardware_id);
    if (n < 0 || (size_t)n >= sizeof dev->username)
        return FLOOR_ERR_TOO_BIG;
    dev->prefix_len = strlen(opt->project) + 1 + strlen(opt->hardware_id) + 1;
    if (dev->prefix_len + 16 > FLOOR_TOPIC_MAX)
        return FLOOR_ERR_TOO_BIG;
    return build_url(dev, "/v1/devices/claim");
}

/* POST dev->req to `path`; leaves the answer in dev->resp and dev->http_status. */
static int post(floor_device_t *dev, const char *path, size_t body_len)
{
    int rc = build_url(dev, path);
    if (rc != FLOOR_OK)
        return rc;
    dev->http_status = 0;
    dev->resp[0] = '\0';
    if (dev->opt.transport.http_post(dev->opt.transport.ctx, dev->url_buf, dev->req, body_len,
                                     &dev->http_status, dev->resp, sizeof dev->resp) != 0)
        return FLOOR_ERR_TRANSPORT;
    return FLOOR_OK;
}

static int resp_string(floor_device_t *dev, const char *key, char *out, size_t cap)
{
    floor_json_value_t v;
    if (floor_json_find(dev->resp, strlen(dev->resp), key, &v) != 1)
        return FLOOR_ERR_PROTOCOL;
    return floor_json_string(&v, out, cap) == 0 ? FLOOR_OK : FLOOR_ERR_TOO_BIG;
}

int floor_claim(floor_device_t *dev)
{
    uint8_t xy[64];
    char x[48], y[48], status[16];
    floor_jw_t w;
    int len, rc;
    if (dev->opt.signer.public_key(dev->opt.signer.ctx, xy) != 0)
        return FLOOR_ERR_CRYPTO;
    floor_base64url(xy, 32, x, sizeof x);
    floor_base64url(xy + 32, 32, y, sizeof y);

    floor_jw_init(&w, dev->req, sizeof dev->req);
    floor_jw_str(&w, "project", dev->opt.project);
    floor_jw_str(&w, "hardware_id", dev->opt.hardware_id);
    floor_jw_object(&w, "public_key");
    floor_jw_str(&w, "kty", "EC");
    floor_jw_str(&w, "crv", "P-256");
    floor_jw_str(&w, "x", x);
    floor_jw_str(&w, "y", y);
    floor_jw_end(&w);
    if (dev->opt.claim_code)
        floor_jw_str(&w, "claim_code", dev->opt.claim_code);
    if (dev->opt.certificate_chain)
        floor_jw_str(&w, "certificate_chain", dev->opt.certificate_chain);
    if (dev->opt.kind)
        floor_jw_str(&w, "kind", dev->opt.kind);
    if (dev->opt.firmware_version)
        floor_jw_str(&w, "firmware_version", dev->opt.firmware_version);
    len = floor_jw_finish(&w);
    if (len < 0)
        return FLOOR_ERR_TOO_BIG;

    rc = post(dev, "/v1/devices/claim", (size_t)len);
    if (rc != FLOOR_OK)
        return rc;
    switch (dev->http_status) {
    case 200:
    case 201:
        break;
    case 403:
        return FLOOR_ERR_REFUSED;
    case 409:
        return FLOOR_ERR_CONFLICT;
    default:
        return FLOOR_ERR_HTTP;
    }
    if (resp_string(dev, "status", status, sizeof status) != FLOOR_OK)
        return FLOOR_ERR_PROTOCOL;
    resp_string(dev, "device_id", dev->device_id, sizeof dev->device_id);
    resp_string(dev, "key_fingerprint", dev->key_fingerprint, sizeof dev->key_fingerprint);
    if (resp_string(dev, "org", dev->org, sizeof dev->org) != FLOOR_OK)
        dev->org[0] = '\0'; /* none, null, or a floord from before organizations */
    if (strcmp(status, "active") == 0)
        dev->status = FLOOR_ACTIVE;
    else if (strcmp(status, "pending") == 0)
        dev->status = FLOOR_PENDING;
    else
        return FLOOR_ERR_PROTOCOL;
    return FLOOR_OK;
}

/* The ES256 assertion that proves the device holds its key, in dev->assertion. */
static int make_assertion(floor_device_t *dev, int64_t now)
{
    /* base64url of {"alg":"ES256","typ":"JWT"} */
    static const char header[] = "eyJhbGciOiJFUzI1NiIsInR5cCI6IkpXVCJ9";
    char claims[320];
    uint8_t digest[32], rs[64];
    floor_sha256_t sha;
    floor_jw_t w;
    char *a = dev->assertion;
    size_t cap = sizeof dev->assertion, n;
    int len, enc;
    char iss[136];

    snprintf(iss, sizeof iss, "%s/%s", dev->opt.project, dev->opt.hardware_id);
    if (build_url(dev, "/v1/devices/token") != FLOOR_OK)
        return FLOOR_ERR_TOO_BIG;
    floor_jw_init(&w, claims, sizeof claims);
    floor_jw_str(&w, "iss", iss);
    floor_jw_str(&w, "aud", dev->url_buf);
    floor_jw_int(&w, "iat", now);
    floor_jw_int(&w, "exp", now + ASSERTION_LIFETIME);
    len = floor_jw_finish(&w);
    if (len < 0)
        return FLOOR_ERR_TOO_BIG;

    n = sizeof header - 1;
    memcpy(a, header, n);
    a[n++] = '.';
    enc = floor_base64url((const uint8_t *)claims, (size_t)len, a + n, cap - n);
    if (enc < 0)
        return FLOOR_ERR_TOO_BIG;
    n += (size_t)enc;

    floor_sha256_init(&sha);
    floor_sha256_update(&sha, a, n);
    floor_sha256_final(&sha, digest);
    if (dev->opt.signer.sign_digest(dev->opt.signer.ctx, digest, rs) != 0)
        return FLOOR_ERR_CRYPTO;
    if (n + 1 >= cap)
        return FLOOR_ERR_TOO_BIG;
    a[n++] = '.';
    enc = floor_base64url(rs, 64, a + n, cap - n);
    if (enc < 0)
        return FLOOR_ERR_TOO_BIG;
    return FLOOR_OK;
}

int floor_fetch_token(floor_device_t *dev)
{
    floor_jw_t w;
    floor_json_value_t v;
    int64_t now = dev->opt.now(dev->opt.user), expires_in = 0;
    int len, rc;

    rc = make_assertion(dev, now);
    if (rc != FLOOR_OK)
        return rc;
    floor_jw_init(&w, dev->req, sizeof dev->req);
    floor_jw_str(&w, "assertion", dev->assertion);
    if (dev->opt.firmware_version)
        floor_jw_str(&w, "firmware_version", dev->opt.firmware_version);
    len = floor_jw_finish(&w);
    if (len < 0)
        return FLOOR_ERR_TOO_BIG;

    rc = post(dev, "/v1/devices/token", (size_t)len);
    if (rc != FLOOR_OK)
        return rc;
    switch (dev->http_status) {
    case 200:
        break;
    case 401:
        return FLOOR_ERR_UNAUTHORIZED;
    case 403:
        if (strstr(dev->resp, "waiting for approval")) {
            dev->status = FLOOR_PENDING;
            return FLOOR_ERR_PENDING;
        }
        dev->status = FLOOR_UNCLAIMED;
        return FLOOR_ERR_REVOKED;
    default:
        return FLOOR_ERR_HTTP;
    }
    /* Check the answer before touching the token, so a bad one keeps the old token. */
    if (floor_json_find(dev->resp, strlen(dev->resp), "access_token", &v) != 1)
        return FLOOR_ERR_PROTOCOL;
    if (v.len + 1 > sizeof dev->token)
        return FLOOR_ERR_TOO_BIG;
    if (floor_json_find(dev->resp, strlen(dev->resp), "expires_in", &v) == 1)
        floor_json_int(&v, &expires_in);
    if (expires_in <= 0)
        expires_in = 3600;
    rc = resp_string(dev, "access_token", dev->token, sizeof dev->token);
    if (rc != FLOOR_OK)
        return rc;
    resp_string(dev, "mqtt_username", dev->username, sizeof dev->username);
    dev->token_expires_at = now + expires_in;
    dev->renew_at = dev->token_expires_at - RENEW_BEFORE - (int64_t)(next_random(dev) % RENEW_SPREAD);
    if (dev->renew_at < now + 60)
        dev->renew_at = now + 60;
    dev->status = FLOOR_ACTIVE;
    return FLOOR_OK;
}

static int subscribe_all(floor_device_t *dev)
{
    static const char *const own[] = {"cmd", "config", "ota"};
    const floor_transport_t *t = &dev->opt.transport;
    size_t i;
    for (i = 0; i < sizeof own / sizeof own[0]; i++) {
        if (build_topic(dev, own[i]) != FLOOR_OK ||
            t->mqtt_subscribe(t->ctx, dev->topic, 1) != 0)
            return FLOOR_ERR_TRANSPORT;
    }
    if (dev->opt.on_connect_ring) {
        if (build_topic(dev, "connect/ring") != FLOOR_OK ||
            t->mqtt_subscribe(t->ctx, dev->topic, 1) != 0)
            return FLOOR_ERR_TRANSPORT;
    }
    if (dev->opt.subscribe) {
        for (i = 0; dev->opt.subscribe[i]; i++) {
            if (build_topic(dev, dev->opt.subscribe[i]) != FLOOR_OK)
                return FLOOR_ERR_TOO_BIG;
            if (t->mqtt_subscribe(t->ctx, dev->topic, 1) != 0)
                return FLOOR_ERR_TRANSPORT;
        }
    }
    return FLOOR_OK;
}

int floor_connect(floor_device_t *dev)
{
    const floor_transport_t *t = &dev->opt.transport;
    int64_t now = dev->opt.now(dev->opt.user);
    int rc;
    if (dev->connected) {
        t->mqtt_disconnect(t->ctx);
        dev->connected = 0;
    }
    if (!dev->token[0] || now >= dev->token_expires_at - RENEW_BEFORE) {
        rc = floor_fetch_token(dev);
        if (rc != FLOOR_OK) {
            dev->attempts++;
            dev->was_connected = 0;
            return rc;
        }
    }
    /* The username is also the client id: connecting again takes the old session over. */
    if (t->mqtt_connect(t->ctx, dev->username, dev->username, dev->token) != 0) {
        dev->attempts++;
        dev->was_connected = 0;
        return FLOOR_ERR_TRANSPORT;
    }
    dev->connected = 1;
    rc = subscribe_all(dev);
    if (rc != FLOOR_OK) {
        t->mqtt_disconnect(t->ctx);
        dev->connected = 0;
        dev->attempts++;
        dev->was_connected = 0;
        return rc;
    }
    dev->attempts = 0;
    dev->was_connected = 1;
    dev->flush_after = now + (int64_t)(next_random(dev) % (FLUSH_SPREAD + 1));
    return rc;
}

uint32_t floor_retry_delay_ms(floor_device_t *dev)
{
    uint32_t d;
    unsigned i;
    if (dev->was_connected) {
        /* Dropped while up: everyone likely did. Spread the comeback. */
        dev->was_connected = 0;
        return next_random(dev) % (RECONNECT_SPREAD_MS + 1);
    }
    d = BACKOFF_MIN_MS;
    for (i = 1; i < dev->attempts && d < BACKOFF_MAX_MS; i++)
        d *= 2;
    if (d > BACKOFF_MAX_MS)
        d = BACKOFF_MAX_MS;
    return d / 2 + next_random(dev) % (d / 2 + 1);
}

int floor_tick(floor_device_t *dev)
{
    int64_t now = dev->opt.now(dev->opt.user);
    int rc;
    if (!dev->connected)
        return FLOOR_OK;
    if (now < dev->renew_at) {
        if (dev->outbox_count && now >= dev->flush_after)
            floor_outbox_flush(dev, FLOOR_FLUSH_PER_TICK);
        return FLOOR_OK;
    }
    rc = floor_fetch_token(dev);
    if (rc != FLOOR_OK)
        return rc; /* keep the connection; try again on the next tick */
    return floor_connect(dev);
}

void floor_connection_lost(floor_device_t *dev)
{
    dev->connected = 0;
}

void floor_disconnect(floor_device_t *dev)
{
    if (dev->connected)
        dev->opt.transport.mqtt_disconnect(dev->opt.transport.ctx);
    dev->connected = 0;
}

/* ---- Messages from Floor ------------------------------------------------------------------ */

static void get_str(const char *json, size_t len, const char *key, char *out, size_t cap)
{
    floor_json_value_t v;
    out[0] = '\0';
    if (floor_json_find(json, len, key, &v) == 1 && floor_json_string(&v, out, cap) != 0)
        out[0] = '\0';
}

static int64_t get_int(const char *json, size_t len, const char *key)
{
    floor_json_value_t v;
    int64_t x = 0;
    if (floor_json_find(json, len, key, &v) == 1)
        floor_json_int(&v, &x);
    return x;
}

static int handle_command(floor_device_t *dev, const char *json, size_t len)
{
    floor_command_t cmd;
    floor_json_value_t v;
    if (floor_json_find(json, len, "id", &v) != 1 || floor_json_string(&v, cmd.id, sizeof cmd.id))
        return FLOOR_ERR_PROTOCOL;
    get_str(json, len, "name", cmd.name, sizeof cmd.name);
    if (floor_json_find(json, len, "args", &v) == 1) {
        cmd.args = v.start;
        cmd.args_len = v.len;
    } else {
        cmd.args = "null";
        cmd.args_len = 4;
    }
    cmd.sent_at = get_int(json, len, "sent_at");
    cmd.expires_at = get_int(json, len, "expires_at");
    /* Floor has already marked it timed out. */
    if (cmd.expires_at && dev->opt.now(dev->opt.user) > cmd.expires_at)
        return FLOOR_OK;
    if (dev->opt.on_command)
        dev->opt.on_command(dev, &cmd, dev->opt.user);
    return FLOOR_OK;
}

static int handle_config(floor_device_t *dev, const char *json, size_t len)
{
    floor_desired_t d;
    floor_json_value_t v;
    if (len == 0)
        return FLOOR_OK;
    d.version = get_int(json, len, "version");
    if (floor_json_find(json, len, "config", &v) != 1 || v.type != FLOOR_JSON_OBJECT)
        return FLOOR_ERR_PROTOCOL;
    d.config = v.start;
    d.config_len = v.len;
    if (dev->opt.on_config)
        dev->opt.on_config(dev, &d, dev->opt.user);
    return FLOOR_OK;
}

static int handle_ota(floor_device_t *dev, const char *json, size_t len)
{
    floor_ota_offer_t *o = &dev->ota;
    floor_json_value_t v;
    if (len == 0) {
        if (dev->opt.on_ota)
            dev->opt.on_ota(dev, NULL, dev->opt.user);
        return FLOOR_OK;
    }
    memset(o, 0, sizeof *o);
    if (floor_json_find(json, len, "release", &v) != 1 ||
        floor_json_string(&v, o->release, sizeof o->release) != 0)
        return FLOOR_ERR_PROTOCOL;
    if (floor_json_find(json, len, "url", &v) != 1 ||
        floor_json_string(&v, o->url, sizeof o->url) != 0)
        return FLOOR_ERR_TOO_BIG;
    get_str(json, len, "target", o->target, sizeof o->target);
    get_str(json, len, "kind", o->kind, sizeof o->kind);
    get_str(json, len, "version", o->version, sizeof o->version);
    get_str(json, len, "sha256", o->sha256, sizeof o->sha256);
    get_str(json, len, "signature", o->signature, sizeof o->signature);
    get_str(json, len, "key", o->key, sizeof o->key);
    o->size = get_int(json, len, "size");
    o->offered_at = get_int(json, len, "offered_at");
    if (dev->opt.on_ota)
        dev->opt.on_ota(dev, o, dev->opt.user);
    return FLOOR_OK;
}

int floor_handle_message(floor_device_t *dev, const char *topic, const uint8_t *payload,
                         size_t len)
{
    const char *sub;
    const char *json = (const char *)payload;
    size_t plen = strlen(dev->opt.project), hlen = strlen(dev->opt.hardware_id);
    if (!topic || strlen(topic) < dev->prefix_len || strncmp(topic, dev->opt.project, plen) != 0 ||
        topic[plen] != '/' || strncmp(topic + plen + 1, dev->opt.hardware_id, hlen) != 0 ||
        topic[plen + 1 + hlen] != '/')
        return FLOOR_OK;
    sub = topic + dev->prefix_len;
    if (strcmp(sub, "cmd") == 0)
        return handle_command(dev, json, len);
    if (strcmp(sub, "config") == 0)
        return handle_config(dev, json, len);
    if (strcmp(sub, "ota") == 0)
        return handle_ota(dev, json, len);
    if (strcmp(sub, "connect/ring") == 0 && dev->opt.on_connect_ring) {
        floor_connect_ring_t r;
        memset(&r, 0, sizeof r);
        get_str(json, len, "session", r.session, sizeof r.session);
        get_str(json, len, "ticket", r.ticket, sizeof r.ticket);
        get_str(json, len, "url", r.url, sizeof r.url);
        get_str(json, len, "kind", r.kind, sizeof r.kind);
        get_str(json, len, "expires_at", r.expires_at, sizeof r.expires_at);
        r.cols = (int)get_int(json, len, "cols");
        r.rows = (int)get_int(json, len, "rows");
        if (!r.session[0] || !r.ticket[0] || !r.url[0])
            return FLOOR_ERR_PROTOCOL;
        dev->opt.on_connect_ring(dev, &r, dev->opt.user);
        return FLOOR_OK;
    }
    if (dev->opt.on_message)
        dev->opt.on_message(dev, sub, payload, len, dev->opt.user);
    return FLOOR_OK;
}

/* ---- Messages to Floor -------------------------------------------------------------------- */

int floor_publish(floor_device_t *dev, const char *subtopic, const void *payload, size_t len,
                  int qos, int retain)
{
    const floor_transport_t *t = &dev->opt.transport;
    int rc;
    if (!dev->connected)
        return FLOOR_ERR_STATE;
    rc = build_topic(dev, subtopic);
    if (rc != FLOOR_OK)
        return rc;
    return t->mqtt_publish(t->ctx, dev->topic, payload, len, qos, retain) == 0
               ? FLOOR_OK
               : FLOOR_ERR_TRANSPORT;
}

/* ---- The outbox --------------------------------------------------------------------------- */

int floor_outbox_init(floor_device_t *dev, void *buf, size_t cap)
{
    if (!dev || !buf || cap < 64)
        return FLOOR_ERR_ARG;
    dev->outbox = (char *)buf;
    dev->outbox_cap = cap - 1; /* a spare byte for the batch's closing ']' */
    dev->outbox_len = 0;
    dev->outbox_count = 0;
    memset(&dev->outbox_stats, 0, sizeof dev->outbox_stats);
    return FLOOR_OK;
}

floor_outbox_stats_t floor_outbox_stats(const floor_device_t *dev)
{
    floor_outbox_stats_t s = dev->outbox_stats;
    s.queued = dev->outbox_count;
    s.queued_bytes = dev->outbox_len;
    return s;
}

/* The length of the first record (",{...}") in the outbox. */
static size_t first_record(const floor_device_t *dev)
{
    floor_json_value_t v;
    const char *start = dev->outbox + 1, *end = dev->outbox + dev->outbox_len;
    const char *after = floor_json_skip(start, end, &v);
    return after ? (size_t)(after - dev->outbox) : dev->outbox_len;
}

static void drop_first(floor_device_t *dev)
{
    size_t n = first_record(dev);
    memmove(dev->outbox, dev->outbox + n, dev->outbox_len - n);
    dev->outbox_len -= n;
    dev->outbox_count--;
}

/* A reading's time in unix ms (its "ts": seconds or ms), or -1. */
static int64_t record_ms(const char *json, size_t len)
{
    floor_json_value_t v;
    double t;
    if (floor_json_find(json, len, "ts", &v) != 1 || floor_json_double(&v, &t) != 0)
        return -1;
    return t > 1e11 ? (int64_t)t : (int64_t)(t * 1000.0);
}

/* Write `json` with "ts" into `out` (a ',' first when `comma`). Returns the length, or -1. */
static int stamped(const char *json, size_t len, int64_t now_ms, char *out, size_t cap, int comma)
{
    floor_json_value_t v;
    size_t n = 0, body;
    int k;
    while (len && (json[0] == ' ' || json[0] == '\n' || json[0] == '\r' || json[0] == '\t')) {
        json++;
        len--;
    }
    while (len && (json[len - 1] == ' ' || json[len - 1] == '\n' || json[len - 1] == '\r' ||
                   json[len - 1] == '\t'))
        len--;
    if (len < 2 || json[0] != '{' || json[len - 1] != '}')
        return -1;
    if (comma) {
        if (cap < 1)
            return -1;
        out[n++] = ',';
    }
    if (floor_json_find(json, len, "ts", &v) == 1) {
        if (n + len > cap)
            return -1;
        memcpy(out + n, json, len);
        return (int)(n + len);
    }
    body = len - 1; /* without the closing brace */
    {
        size_t i = 1;
        while (i < body && (json[i] == ' ' || json[i] == '\n' || json[i] == '\r' || json[i] == '\t'))
            i++;
        if (n + body > cap)
            return -1;
        memcpy(out + n, json, body);
        n += body;
        k = snprintf(out + n, cap - n, "%s\"ts\":%lld}", i < body ? "," : "", (long long)now_ms);
    }
    if (k < 0 || (size_t)k >= cap - n)
        return -1;
    return (int)(n + (size_t)k);
}

static int outbox_push(floor_device_t *dev, const char *json, size_t len, int64_t now_ms)
{
    char *tail;
    int n;
    size_t need = len + 32;
    if (need > dev->outbox_cap) {
        dev->outbox_stats.dropped_full++;
        return FLOOR_ERR_TOO_BIG;
    }
    while (dev->outbox_count && dev->outbox_len + need > dev->outbox_cap) {
        drop_first(dev);
        dev->outbox_stats.dropped_full++;
    }
    tail = dev->outbox + dev->outbox_len;
    n = stamped(json, len, now_ms, tail, dev->outbox_cap - dev->outbox_len, 1);
    if (n < 0)
        return FLOOR_ERR_ARG;
    dev->outbox_len += (size_t)n;
    dev->outbox_count++;
    return FLOOR_OK;
}

int floor_outbox_flush(floor_device_t *dev, int max_batches)
{
    int sent = 0;
    int64_t oldest = (dev->opt.now(dev->opt.user) - FLOOR_OUTBOX_MAX_AGE) * 1000;
    while (dev->outbox && dev->outbox_count && dev->connected && sent < max_batches) {
        size_t end = 0, count = 0, rec;
        char saved;
        int rc;
        /* Too old for Floor to file at the right time: drop. */
        while (dev->outbox_count) {
            rec = first_record(dev);
            if (record_ms(dev->outbox + 1, rec - 1) >= oldest)
                break;
            drop_first(dev);
            dev->outbox_stats.dropped_old++;
        }
        if (!dev->outbox_count)
            break;
        /* As many readings as fit, from the front. */
        while (count < dev->outbox_count && count < FLOOR_BATCH_MAX) {
            floor_json_value_t v;
            const char *after = floor_json_skip(dev->outbox + end + 1,
                                                dev->outbox + dev->outbox_len, &v);
            rec = after ? (size_t)(after - (dev->outbox + end)) : dev->outbox_len - end;
            if (count > 0 && end + rec + 1 > FLOOR_BATCH_BYTES)
                break;
            end += rec;
            count++;
        }
        /* ",{a},{b}" becomes "[{a},{b}]" in place for the publish, then goes back. */
        saved = dev->outbox[end];
        dev->outbox[0] = '[';
        dev->outbox[end] = ']';
        rc = floor_publish(dev, "telemetry/batch", dev->outbox, end + 1, 1, 0);
        dev->outbox[0] = ',';
        dev->outbox[end] = saved;
        if (rc != FLOOR_OK)
            break;
        memmove(dev->outbox, dev->outbox + end, dev->outbox_len - end);
        dev->outbox_len -= end;
        dev->outbox_count -= count;
        dev->outbox_stats.sent += (uint32_t)count;
        sent++;
    }
    return sent;
}

int floor_publish_telemetry(floor_device_t *dev, const char *json)
{
    int64_t now_ms;
    size_t len = strlen(json);
    int n, rc;
    if (!dev->outbox)
        return floor_publish(dev, "telemetry", json, len, 0, 0);
    now_ms = dev->opt.now(dev->opt.user) * 1000;
    if (dev->connected && dev->outbox_count == 0) {
        n = stamped(json, len, now_ms, dev->req, sizeof dev->req, 0);
        if (n < 0)
            return FLOOR_ERR_TOO_BIG;
        rc = floor_publish(dev, "telemetry", dev->req, (size_t)n, 0, 0);
        if (rc == FLOOR_OK)
            return rc;
    }
    return outbox_push(dev, json, len, now_ms);
}

int floor_publish_health(floor_device_t *dev, const char *json)
{
    return floor_publish(dev, "health", json, strlen(json), 0, 0);
}

static int ack(floor_device_t *dev, const char *id, int ok, const char *result, const char *error)
{
    floor_jw_t w;
    int len;
    floor_jw_init(&w, dev->req, sizeof dev->req);
    floor_jw_str(&w, "id", id);
    floor_jw_bool(&w, "ok", ok);
    if (ok && result)
        floor_jw_raw(&w, "result", result, strlen(result));
    if (!ok)
        floor_jw_str(&w, "error", error ? error : "failed");
    len = floor_jw_finish(&w);
    if (len < 0)
        return FLOOR_ERR_TOO_BIG;
    return floor_publish(dev, "cmd/ack", dev->req, (size_t)len, 1, 0);
}

int floor_ack_command(floor_device_t *dev, const char *command_id, const char *result_json)
{
    return ack(dev, command_id, 1, result_json, NULL);
}

int floor_fail_command(floor_device_t *dev, const char *command_id, const char *error)
{
    return ack(dev, command_id, 0, NULL, error);
}

int floor_report_state(floor_device_t *dev, int64_t version, const char *config_json)
{
    floor_jw_t w;
    int len;
    floor_jw_init(&w, dev->req, sizeof dev->req);
    floor_jw_int(&w, "version", version);
    floor_jw_raw(&w, "config", config_json ? config_json : "{}",
                 config_json ? strlen(config_json) : 2);
    len = floor_jw_finish(&w);
    if (len < 0)
        return FLOOR_ERR_TOO_BIG;
    return floor_publish(dev, "state", dev->req, (size_t)len, 1, 1);
}

int floor_report_ota(floor_device_t *dev, const char *release, const char *state, int progress,
                     const char *version, const char *error)
{
    floor_jw_t w;
    int len;
    if (!release || !state)
        return FLOOR_ERR_ARG;
    floor_jw_init(&w, dev->req, sizeof dev->req);
    floor_jw_str(&w, "release", release);
    floor_jw_str(&w, "state", state);
    if (progress >= 0)
        floor_jw_int(&w, "progress", progress > 100 ? 100 : progress);
    if (version)
        floor_jw_str(&w, "version", version);
    if (error)
        floor_jw_str(&w, "error", error);
    len = floor_jw_finish(&w);
    if (len < 0)
        return FLOOR_ERR_TOO_BIG;
    return floor_publish(dev, "ota/status", dev->req, (size_t)len, 1, 0);
}

const char *floor_strerror(int err)
{
    switch (err) {
    case FLOOR_OK: return "ok";
    case FLOOR_ERR_ARG: return "bad option or argument";
    case FLOOR_ERR_TOO_BIG: return "a buffer is too small (raise FLOOR_*_MAX)";
    case FLOOR_ERR_TRANSPORT: return "the network call failed";
    case FLOOR_ERR_CRYPTO: return "the signer failed";
    case FLOOR_ERR_PROTOCOL: return "Floor's answer wasn't understood";
    case FLOOR_ERR_PENDING: return "waiting for approval";
    case FLOOR_ERR_REVOKED: return "the device was revoked; it must claim again";
    case FLOOR_ERR_REFUSED: return "the project refused this key or certificate";
    case FLOOR_ERR_CONFLICT: return "the hardware ID is registered with another key";
    case FLOOR_ERR_UNAUTHORIZED: return "the assertion was refused (signature, audience or clock)";
    case FLOOR_ERR_HTTP: return "unexpected HTTP status";
    case FLOOR_ERR_STATE: return "not connected";
    default: return "unknown error";
    }
}
