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
/* With this many readings waiting after a connect, wait up to FLUSH_SPREAD_MS before sending. */
#define BACKLOG 20
#define FLUSH_SPREAD_MS 3000u
/* A connection that lasted this long was a good one (ms): the backoff starts over. */
#define LASTED_MS 60000
/* Batches grow when acknowledged within QUICK_MS, and shrink when lost with the connection. */
#define QUICK_MS 2000
#define LEAST_BATCH 512u
/* After a failed renewal, leave Floor alone this long, plus up to as much again (s). */
#define RENEW_AGAIN 30
/* After this many failed connects in a row, get a new token: the broker may refuse this one. */
#define TOKEN_TRIES 3
/* A clock before 2024 hasn't been set (ms). */
#define CLOCK_SET_MS 1704067200000LL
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

/* Unix time in ms, as well as the device knows it. */
static int64_t wall_ms(floor_device_t *dev)
{
    return dev->opt.now_ms ? dev->opt.now_ms(dev->opt.user) : dev->opt.now(dev->opt.user) * 1000;
}

/* For how long things take (ms): a clock that isn't set back, when there is one. */
static int64_t floor_clock(floor_device_t *dev)
{
    return dev->opt.uptime_ms ? dev->opt.uptime_ms(dev->opt.user) : wall_ms(dev);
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
        !opt->signer.public_key || !opt->signer.sign_digest || !t->mqtt_send != !t->mqtt_acked)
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

static int claim(floor_device_t *dev)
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

int floor_claim(floor_device_t *dev)
{
    int rc = claim(dev);
    if (rc != FLOOR_OK)
        dev->attempts++; /* so trying again backs off */
    return rc;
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
        if (strstr(dev->resp, "revoked")) {
            dev->status = FLOOR_UNCLAIMED;
            return FLOOR_ERR_REVOKED;
        }
        /* Not Floor's 403: a captive portal or a proxy on the way. It passes. */
        return FLOOR_ERR_HTTP;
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

/* Whatever was in flight is lost with the connection: it goes out again on the next one, in
 * smaller pieces in case the link couldn't take it. */
static void land(floor_device_t *dev)
{
    if (!dev->fly_id)
        return;
    dev->fly_id = 0;
    dev->fly_len = dev->fly_count = 0;
    dev->batch_bytes = dev->batch_bytes / 2 > LEAST_BATCH ? dev->batch_bytes / 2 : LEAST_BATCH;
}

int floor_connect(floor_device_t *dev)
{
    const floor_transport_t *t = &dev->opt.transport;
    int64_t now = dev->opt.now(dev->opt.user);
    int rc;
    land(dev);
    if (dev->connected) {
        if (floor_clock(dev) - dev->up_since >= LASTED_MS)
            dev->attempts = 0;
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
        if (dev->attempts % TOKEN_TRIES == 0)
            dev->token[0] = '\0';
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
    dev->was_connected = 1;
    dev->up_since = floor_clock(dev);
    dev->flush_after = dev->up_since;
    if (dev->outbox_count >= BACKLOG)
        dev->flush_after += next_random(dev) % (FLUSH_SPREAD_MS + 1);
    return rc;
}

uint32_t floor_retry_delay_ms(floor_device_t *dev)
{
    uint32_t d, spread = 0;
    unsigned i;
    if (dev->was_connected) {
        /* Dropped while up: everyone likely did. Spread the comeback. */
        dev->was_connected = 0;
        spread = next_random(dev) % (RECONNECT_SPREAD_MS + 1);
        if (floor_clock(dev) - dev->up_since >= LASTED_MS) {
            dev->attempts = 0;
            return spread;
        }
        /* It didn't last: something is wrong with it, so back off as well. */
        dev->attempts++;
    }
    d = BACKOFF_MIN_MS;
    for (i = 1; i < dev->attempts && d < BACKOFF_MAX_MS; i++)
        d *= 2;
    if (d > BACKOFF_MAX_MS)
        d = BACKOFF_MAX_MS;
    return spread + d / 2 + next_random(dev) % (d / 2 + 1);
}

/* Whether the backlog may go: not right after connecting. A wait longer than there ever is
 * means the clock was set back meanwhile. */
static int may_flush(floor_device_t *dev)
{
    int64_t left = dev->flush_after - floor_clock(dev);
    return left <= 0 || left > (int64_t)FLUSH_SPREAD_MS;
}

int floor_tick(floor_device_t *dev)
{
    int64_t now;
    int rc;
    if (!dev->connected)
        return FLOOR_OK;
    if (dev->outbox_count && may_flush(dev))
        floor_outbox_flush(dev, FLOOR_FLUSH_PER_TICK);
    now = dev->opt.now(dev->opt.user);
    /* The outbox may have given up on the connection. Don't cut off a batch in flight for the
     * renewal either, unless the token is about to run out. */
    if (!dev->connected || now < dev->renew_at ||
        (dev->fly_id && now < dev->token_expires_at - 60))
        return FLOOR_OK;
    rc = floor_fetch_token(dev);
    if (rc != FLOOR_OK) {
        /* Keep the connection, and don't ask on every tick. */
        dev->renew_at = now + RENEW_AGAIN + (int64_t)(next_random(dev) % RENEW_AGAIN);
        return rc;
    }
    return floor_connect(dev);
}

void floor_connection_lost(floor_device_t *dev)
{
    land(dev);
    dev->connected = 0;
}

void floor_disconnect(floor_device_t *dev)
{
    if (dev->connected)
        dev->opt.transport.mqtt_disconnect(dev->opt.transport.ctx);
    land(dev);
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
        {
            /* Never to anyone else's server, and not to a ring from before we were online. */
            int64_t until;
            if (!floor_same_origin(r.url, dev->opt.url))
                return FLOOR_ERR_REFUSED;
            if (floor_parse_time(r.expires_at, &until) == 0 && wall_ms(dev) > until)
                return FLOOR_OK;
        }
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

/* ---- The outbox ---------------------------------------------------------------------------
 *
 * Readings lie one after the other as ",{...},{...}", so the first few become a batch by
 * writing "[" over the first comma and "]" behind the last. A header in front says how much is
 * there, for memory that survives a reset. */

#define HEADER 16u
static const uint8_t MAGIC[4] = {'F', 'L', 'O', '1'};

static uint32_t get32(const uint8_t *p)
{
    uint32_t v;
    memcpy(&v, p, 4);
    return v;
}

static void put32(uint8_t *p, uint32_t v)
{
    memcpy(p, &v, 4);
}

/* Say in the header what the outbox holds. */
static void note(floor_device_t *dev)
{
    uint8_t *h = (uint8_t *)dev->outbox - HEADER;
    uint32_t len = (uint32_t)dev->outbox_len, count = (uint32_t)dev->outbox_count;
    memcpy(h, MAGIC, 4);
    put32(h + 4, len);
    put32(h + 8, count);
    put32(h + 12, ~(len ^ (count << 16 | count >> 16)));
}

/* The length of the record (",{...}") at `at`. */
static size_t record_at(const floor_device_t *dev, size_t at)
{
    floor_json_value_t v;
    const char *after =
        floor_json_skip(dev->outbox + at + 1, dev->outbox + dev->outbox_len, &v);
    return after ? (size_t)(after - (dev->outbox + at)) : dev->outbox_len - at;
}

/* A "ts" the SDK wrote before the clock was set ends its record as 13 characters, spaces
 * first: the time since power-on in ms. Once the clock is set the right time takes their
 * place. Returns the 13 characters, or NULL. */
static char *unset_ts(char *rec, size_t len)
{
    char *t = rec + len - 14;
    int i;
    if (len < 21 || rec[len - 1] != '}' || memcmp(t - 5, "\"ts\":", 5) != 0 || *t != ' ')
        return NULL;
    for (i = 0; i < 13; i++)
        if (t[i] != ' ' && t[i] != '-' && (t[i] < '0' || t[i] > '9'))
            return NULL;
    return t;
}

static int64_t get_uptime(const char *t)
{
    int64_t up = 0;
    int i, neg = 0;
    for (i = 0; i < 13; i++) {
        if (t[i] == '-')
            neg = 1;
        else if (t[i] != ' ')
            up = up * 10 + (t[i] - '0');
    }
    return neg ? -up : up;
}

/* Write `v` over the 13 characters, if it fits. */
static void set_ts(char *t, int64_t v)
{
    char text[24];
    if (snprintf(text, sizeof text, "%13lld", (long long)v) == 13)
        memcpy(t, text, 13);
}

/* Once the clock is set, give the readings from before their time. */
static void settle(floor_device_t *dev)
{
    int64_t now = wall_ms(dev), zero;
    size_t at, n;
    char *t;
    if (!dev->unset || now < CLOCK_SET_MS)
        return;
    zero = now - dev->opt.uptime_ms(dev->opt.user);
    for (at = 0; at < dev->outbox_len; at += n) {
        n = record_at(dev, at);
        t = unset_ts(dev->outbox + at, n);
        if (t)
            set_ts(t, zero + get_uptime(t));
    }
    dev->unset = 0;
}

/* The outbox outlived a reset, but the time since power-on may have started over. Then its
 * readings from before the clock was set count as taken just before this start. */
static void rebase(floor_device_t *dev)
{
    int64_t up, last = 0;
    size_t at, n;
    char *t;
    int shift = 0;
    if (!dev->opt.uptime_ms)
        return;
    up = dev->opt.uptime_ms(dev->opt.user);
    for (at = 0; at < dev->outbox_len; at += n) {
        n = record_at(dev, at);
        t = unset_ts(dev->outbox + at, n);
        if (t && (!shift || get_uptime(t) > last)) {
            last = get_uptime(t);
            shift = 1;
        }
    }
    dev->unset = shift;
    if (!shift || last <= up)
        return;
    for (at = 0; at < dev->outbox_len; at += n) {
        n = record_at(dev, at);
        t = unset_ts(dev->outbox + at, n);
        if (t)
            set_ts(t, get_uptime(t) - last + up);
    }
}

/* What the memory held before a reset, if every record in it is whole. */
static int adopt(floor_device_t *dev)
{
    const uint8_t *h = (const uint8_t *)dev->outbox - HEADER;
    uint32_t len = get32(h + 4), count = get32(h + 8);
    size_t at = 0, n = 0;
    if (memcmp(h, MAGIC, 4) != 0 || get32(h + 12) != ~(len ^ (count << 16 | count >> 16)) ||
        len > dev->outbox_cap)
        return 0;
    while (at < len) {
        floor_json_value_t v;
        const char *start = dev->outbox + at, *after;
        /* A batch was being sent when it reset: "[" is still where the comma goes. */
        if (*start != ',' && !(at == 0 && *start == '['))
            return 0;
        after = floor_json_skip(start + 1, dev->outbox + len, &v);
        if (!after || v.type != FLOOR_JSON_OBJECT)
            return 0;
        at = (size_t)(after - dev->outbox);
        n++;
        /* ...and "]" where the next record's comma does. */
        if (at < len && dev->outbox[at] == ']')
            dev->outbox[at] = ',';
    }
    if (n != count)
        return 0;
    if (len)
        dev->outbox[0] = ',';
    dev->outbox_len = len;
    dev->outbox_count = count;
    rebase(dev);
    return 1;
}

int floor_outbox_init(floor_device_t *dev, void *buf, size_t cap)
{
    if (!dev || !buf || cap < 64 + HEADER)
        return FLOOR_ERR_ARG;
    dev->outbox = (char *)buf + HEADER;
    dev->outbox_cap = cap - HEADER - 1; /* a spare byte for the batch's closing ']' */
    dev->outbox_len = 0;
    dev->outbox_count = 0;
    dev->fly_id = 0;
    dev->fly_len = dev->fly_count = 0;
    dev->unset = 0;
    dev->batch_bytes = FLOOR_BATCH_BYTES / 4 > LEAST_BATCH ? FLOOR_BATCH_BYTES / 4 : LEAST_BATCH;
    memset(&dev->outbox_stats, 0, sizeof dev->outbox_stats);
    if (!adopt(dev))
        note(dev);
    return FLOOR_OK;
}

floor_outbox_stats_t floor_outbox_stats(const floor_device_t *dev)
{
    floor_outbox_stats_t s = dev->outbox_stats;
    s.queued = dev->outbox_count;
    s.queued_bytes = dev->outbox_len;
    return s;
}

/* Take `count` records, `n` bytes from `at`, out. */
static void cut(floor_device_t *dev, size_t at, size_t n, size_t count)
{
    memmove(dev->outbox + at, dev->outbox + at + n, dev->outbox_len - at - n);
    dev->outbox_len -= n;
    dev->outbox_count -= count;
    note(dev);
}

/* A reading's time in unix ms: its "ts" in seconds, ms or RFC 3339. `now` when Floor couldn't
 * read it either, and takes it as now. */
static int64_t record_ms(const char *json, size_t len, int64_t now)
{
    floor_json_value_t v;
    double t;
    char text[48];
    int64_t ms;
    if (floor_json_find(json, len, "ts", &v) != 1)
        return now;
    if (v.type == FLOOR_JSON_STRING)
        return floor_json_string(&v, text, sizeof text) == 0 && floor_parse_time(text, &ms) == 0
                   ? ms
                   : now;
    if (floor_json_double(&v, &t) != 0)
        return now;
    return t > 1e11 ? (int64_t)t : (int64_t)(t * 1000.0);
}

/* The "ts" for a reading taken now, as text. */
static void stamp(floor_device_t *dev, char out[24])
{
    int64_t ms = wall_ms(dev);
    if (ms < CLOCK_SET_MS && dev->opt.uptime_ms) {
        ms = dev->opt.uptime_ms(dev->opt.user);
        if (ms > 999999999999LL)
            ms = 999999999999LL;
        dev->unset = 1;
    }
    /* Floor keeps one point per field and time: no two readings share one. */
    if (ms <= dev->last_stamp && dev->last_stamp - ms < 1000)
        ms = dev->last_stamp + 1;
    dev->last_stamp = ms;
    snprintf(out, 24, "%13lld", (long long)ms);
}

static int space(char c)
{
    return c == ' ' || c == '\n' || c == '\r' || c == '\t';
}

/* Write ",{...}" with "ts" into `out`. Returns the length, -1 when `json` isn't an object, or
 * -2 when it doesn't fit. */
static int stamped(floor_device_t *dev, const char *json, size_t len, char *out, size_t cap)
{
    floor_json_value_t v;
    const char *after;
    char ts[24];
    size_t i = 1;
    int n;
    while (len && space(json[0])) {
        json++;
        len--;
    }
    while (len && space(json[len - 1]))
        len--;
    /* The outbox is read back record by record: only a whole object may go in. */
    after = floor_json_skip(json, json + len, &v);
    if (!after || after != json + len || v.type != FLOOR_JSON_OBJECT)
        return -1;
    if (floor_json_find(json, len, "ts", &v) == 1) {
        if (len + 1 > cap)
            return -2;
        out[0] = ',';
        memcpy(out + 1, json, len);
        return (int)len + 1;
    }
    len--; /* without the closing brace */
    while (i < len && space(json[i]))
        i++;
    stamp(dev, ts);
    if (len + 1 > cap)
        return -2;
    out[0] = ',';
    memcpy(out + 1, json, len);
    n = snprintf(out + 1 + len, cap - 1 - len, "%s\"ts\":%s}", i < len ? "," : "", ts);
    return n < 0 || (size_t)n >= cap - 1 - len ? -2 : (int)(len + 1) + n;
}

static int outbox_push(floor_device_t *dev, const char *json, size_t len)
{
    int n;
    size_t need = len + 32;
    settle(dev);
    if (need > dev->outbox_cap || need > FLOOR_BATCH_BYTES) {
        dev->outbox_stats.dropped_full++; /* it could never be sent */
        return FLOOR_ERR_TOO_BIG;
    }
    while (dev->outbox_len + need > dev->outbox_cap) {
        /* The oldest goes, but never one in flight: then the new one is what doesn't fit. */
        dev->outbox_stats.dropped_full++;
        if (dev->outbox_len <= dev->fly_len)
            return FLOOR_ERR_TOO_BIG;
        cut(dev, dev->fly_len, record_at(dev, dev->fly_len), 1);
    }
    n = stamped(dev, json, len, dev->outbox + dev->outbox_len, dev->outbox_cap - dev->outbox_len);
    if (n < 0)
        return n == -1 ? FLOOR_ERR_ARG : FLOOR_ERR_TOO_BIG;
    dev->outbox_len += (size_t)n;
    dev->outbox_count++;
    note(dev);
    return FLOOR_OK;
}

/* Floor has the first `len` bytes, `count` readings. */
static void stored(floor_device_t *dev, size_t len, size_t count, int64_t took)
{
    /* With more behind it: it was as big as allowed. */
    if (took < QUICK_MS && dev->outbox_count > count)
        dev->batch_bytes *= 2;
    if (dev->batch_bytes > FLOOR_BATCH_BYTES)
        dev->batch_bytes = FLOOR_BATCH_BYTES;
    cut(dev, 0, len, count);
    dev->outbox_stats.sent += (uint32_t)count;
}

int floor_outbox_flush(floor_device_t *dev, int max_batches)
{
    const floor_transport_t *t = &dev->opt.transport;
    int sent = 0;
    if (dev->outbox)
        settle(dev);
    while (dev->outbox && dev->connected) {
        size_t end = 0, count = 0, rec;
        int64_t oldest, now = floor_clock(dev), wall = wall_ms(dev);
        const char *payload;
        size_t len;
        char after;
        int rc;
        if (dev->fly_id) {
            rc = t->mqtt_acked(t->ctx, dev->fly_id);
            if (rc < 0) {
                land(dev); /* the client gave up on it: it goes again */
                continue;
            }
            if (rc == 0) {
                if (now < dev->fly_since)
                    dev->fly_since = now; /* the clock was set back */
                if (now - dev->fly_since > (int64_t)FLOOR_ACK_TIMEOUT * 1000) {
                    /* It takes messages and answers none: start over. */
                    t->mqtt_disconnect(t->ctx);
                    floor_connection_lost(dev);
                }
                break;
            }
            end = dev->fly_len;
            count = dev->fly_count;
            dev->fly_id = 0;
            dev->fly_len = dev->fly_count = 0;
            stored(dev, end, count, now - dev->fly_since);
            continue;
        }
        if (sent >= max_batches)
            break;
        /* Too old for Floor to file at the right time: drop. */
        oldest = wall - (int64_t)FLOOR_OUTBOX_MAX_AGE * 1000;
        while (dev->outbox_count) {
            rec = record_at(dev, 0);
            if (record_ms(dev->outbox + 1, rec - 1, wall) >= oldest)
                break;
            cut(dev, 0, rec, 1);
            dev->outbox_stats.dropped_old++;
        }
        if (!dev->outbox_count)
            break;
        /* As many readings as fit, from the front. */
        while (count < dev->outbox_count && count < FLOOR_BATCH_MAX) {
            rec = record_at(dev, end);
            if (count > 0 && end + rec + 1 > dev->batch_bytes)
                break;
            end += rec;
            count++;
        }
        rc = build_topic(dev, count == 1 ? "telemetry" : "telemetry/batch");
        if (rc != FLOOR_OK)
            break;
        /* ",{a},{b}" becomes "[{a},{b}]" in place for the publish, then goes back. One on its
         * own goes as itself. */
        payload = count == 1 ? dev->outbox + 1 : dev->outbox;
        len = count == 1 ? end - 1 : end + 1;
        after = dev->outbox[end];
        if (count > 1) {
            dev->outbox[0] = '[';
            dev->outbox[end] = ']';
        }
        rc = t->mqtt_send ? t->mqtt_send(t->ctx, dev->topic, payload, len)
                          : t->mqtt_publish(t->ctx, dev->topic, payload, len, 1, 0);
        dev->outbox[0] = ',';
        dev->outbox[end] = after;
        if (t->mqtt_send) {
            if (rc <= 0)
                break;
            dev->fly_id = rc;
            dev->fly_len = end;
            dev->fly_count = count;
            dev->fly_since = now;
        } else {
            if (rc != 0) {
                dev->batch_bytes =
                    dev->batch_bytes / 2 > LEAST_BATCH ? dev->batch_bytes / 2 : LEAST_BATCH;
                break;
            }
            stored(dev, end, count, floor_clock(dev) - now);
        }
        sent++;
    }
    return sent;
}

int floor_publish_telemetry(floor_device_t *dev, const char *json)
{
    int rc;
    if (!dev->outbox)
        return floor_publish(dev, "telemetry", json, strlen(json), 0, 0);
    rc = outbox_push(dev, json, strlen(json));
    if (dev->connected && may_flush(dev))
        floor_outbox_flush(dev, 1);
    return rc;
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
    case FLOOR_ERR_PROTOCOL: return "an answer or a message that isn't in Floor's format";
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
