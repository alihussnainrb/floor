/*
 * Floor device SDK for C (C99).
 *
 * Wraps the device side of Floor's protocol: claim, the hourly device token, MQTT topics,
 * telemetry, settings, commands and firmware update reports. It allocates nothing: every
 * buffer lives in `floor_device_t`, sized by the FLOOR_*_MAX macros below.
 *
 * It does no I/O itself. You give it:
 *   - a transport (`floor_transport_t`): one HTTP POST and four MQTT calls, written on top of
 *     whatever your platform has (esp_http_client and esp-mqtt, Zephyr's HTTP and MQTT clients,
 *     paho, libmosquitto, lwIP);
 *   - a signer (`floor_signer_t`): the device's P-256 key (ports/mbedtls, ports/openssl, or a
 *     secure element);
 *   - a clock (`now`), in unix seconds, kept in sync with NTP, GPS or an RTC; better also
 *     `now_ms` and `uptime_ms`.
 *
 * Calls aren't thread-safe: call them from one task, or guard the device with a mutex.
 */
#ifndef FLOOR_H
#define FLOOR_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define FLOOR_SDK_VERSION "0.2.0"

/* Buffer sizes. Define them before including floor.h (or with -D) to change them. */
#ifndef FLOOR_TOKEN_MAX
#define FLOOR_TOKEN_MAX 1536 /* Floor's device token (about 1,000 bytes) */
#endif
#ifndef FLOOR_REQ_MAX
#define FLOOR_REQ_MAX 1024 /* request bodies and published JSON; add a certificate chain's size */
#endif
#ifndef FLOOR_RESP_MAX
#define FLOOR_RESP_MAX 2048 /* response bodies */
#endif
#ifndef FLOOR_URL_MAX
#define FLOOR_URL_MAX 192 /* Floor's URL plus /v1/devices/claim */
#endif
#ifndef FLOOR_TOPIC_MAX
#define FLOOR_TOPIC_MAX 160 /* <project>/<hardware id>/<subtopic> */
#endif
#ifndef FLOOR_OTA_URL_MAX
#define FLOOR_OTA_URL_MAX 1024 /* a release offer's signed download link */
#endif
#ifndef FLOOR_BATCH_MAX
#define FLOOR_BATCH_MAX 100 /* readings in one telemetry/batch message (Floor takes up to 500) */
#endif
#ifndef FLOOR_BATCH_BYTES
#define FLOOR_BATCH_BYTES 8192 /* the most bytes in one telemetry/batch message; keep it under
                                  your MQTT client's buffer. Batches start at a quarter of it,
                                  grow on a link that keeps up and shrink on one that doesn't. */
#endif
#ifndef FLOOR_FLUSH_PER_TICK
#define FLOOR_FLUSH_PER_TICK 4 /* batches floor_tick sends from the outbox each time */
#endif
#ifndef FLOOR_OUTBOX_MAX_AGE
#define FLOOR_OUTBOX_MAX_AGE (6 * 24 * 3600) /* seconds: Floor files readings over 7 days old at
                                                the time they arrive, so older ones are dropped */
#endif
#ifndef FLOOR_ACK_TIMEOUT
#define FLOOR_ACK_TIMEOUT 120 /* seconds a batch may wait for its acknowledgment before the
                                 connection is taken for broken (floord answers once it has
                                 stored, so not at once while its database restarts) */
#endif

/* Errors: every function returns FLOOR_OK (0) or one of these. */
enum {
    FLOOR_OK = 0,
    FLOOR_ERR_ARG = -1,          /* a bad option or argument */
    FLOOR_ERR_TOO_BIG = -2,      /* didn't fit a buffer: raise the FLOOR_*_MAX it names */
    FLOOR_ERR_TRANSPORT = -3,    /* the HTTP or MQTT call failed (network, TLS, broker) */
    FLOOR_ERR_CRYPTO = -4,       /* the signer failed */
    FLOOR_ERR_PROTOCOL = -5,     /* an answer or a message that isn't in Floor's format */
    FLOOR_ERR_PENDING = -6,      /* waiting for an operator's approval: retry in a few minutes */
    FLOOR_ERR_REVOKED = -7,      /* revoked: no tokens until it claims again */
    FLOOR_ERR_REFUSED = -8,      /* claim 403: the project rejected this key or certificate */
    FLOOR_ERR_CONFLICT = -9,     /* claim 409: the hardware ID is someone else's key */
    FLOOR_ERR_UNAUTHORIZED = -10,/* token 401: bad signature, audience or clock */
    FLOOR_ERR_HTTP = -11,        /* another HTTP status: see dev->http_status */
    FLOOR_ERR_STATE = -12        /* not connected yet, or no token */
};

/* What Floor said about the device. */
typedef enum {
    FLOOR_UNCLAIMED = 0, /* not claimed in this run */
    FLOOR_PENDING,       /* claimed, waiting in quarantine for an operator */
    FLOOR_ACTIVE         /* let in: it can get tokens */
} floor_status_t;

/*
 * The network, written for your platform. Each call returns 0 on success.
 */
typedef struct floor_transport {
    void *ctx;
    /* POST `body` (JSON, `body_len` bytes) to `url` with Content-Type: application/json. Put
     * the status code in *status and the response body in `resp`, NUL-terminated, cut to
     * `resp_cap` - 1 bytes. Return nonzero only when no answer came. */
    int (*http_post)(void *ctx, const char *url, const char *body, size_t body_len,
                     int *status, char *resp, size_t resp_cap);
    /* Connect to Floor's broker: MQTT 3.1.1, clean session, a keep-alive of your choice (30 s
     * is good). Return 0 once the CONNACK accepts. */
    int (*mqtt_connect)(void *ctx, const char *client_id, const char *username,
                        const char *password);
    int (*mqtt_subscribe)(void *ctx, const char *topic, int qos);
    /* With `qos` 1 return 0 only once the broker acknowledged it, if your client can tell. */
    int (*mqtt_publish)(void *ctx, const char *topic, const void *payload, size_t len,
                        int qos, int retain);
    void (*mqtt_disconnect)(void *ctx);
    /* Optional, both or neither: telemetry from the outbox without waiting. mqtt_send hands a
     * QoS 1 publish to your client and returns its id (above 0), or -1; mqtt_acked returns 1
     * once the broker has acknowledged that one, 0 while it hasn't, and -1 when the client gave
     * up on it (it's sent again). Without them telemetry goes through mqtt_publish, and waits
     * as long as that does. */
    int (*mqtt_send)(void *ctx, const char *topic, const void *payload, size_t len);
    int (*mqtt_acked)(void *ctx, int id);
} floor_transport_t;

/*
 * The device's P-256 key. Make it on first boot, keep it (NVS, a root-only file, a secure
 * element) and make a new one only on factory reset. Floor never sees the private key.
 */
typedef struct floor_signer {
    void *ctx;
    /* The public key's X and Y coordinates, 32 bytes each, big-endian. */
    int (*public_key)(void *ctx, uint8_t xy[64]);
    /* ECDSA over a SHA-256 digest: R and S, 32 bytes each, big-endian (not DER; see
     * floor_der_to_raw if your library signs in DER). */
    int (*sign_digest)(void *ctx, const uint8_t digest[32], uint8_t rs[64]);
} floor_signer_t;

/* A command from Floor (on <project>/<device>/cmd). Answer with floor_ack_command. */
typedef struct floor_command {
    char id[64];
    char name[64];
    const char *args;  /* its arguments, raw JSON ("null" when none) */
    size_t args_len;
    int64_t sent_at;
    int64_t expires_at; /* commands past this are dropped before you see them */
} floor_command_t;

/* The desired settings (retained on <project>/<device>/config, so they come on every connect). */
typedef struct floor_desired {
    int64_t version;
    const char *config; /* the settings object, raw JSON */
    size_t config_len;
} floor_desired_t;

/* A Floor Connect ring (on <project>/<device>/connect/ring): somebody asked for a shell or a
 * command. Look at `kind` and leave one you can't do alone. To answer a shell, open a WebSocket to `url`?session=<session>&ticket=<ticket> within 60 seconds and
 * pipe a pseudo-terminal: binary frames are terminal bytes both ways, text frames are JSON
 * ({"type":"resize","cols","rows"} in, {"type":"exit","code"} out). See docs/devices.md. Only
 * answer when the device's own policy allows it. The SDK has checked that `url` is on this
 * device's Floor (opt.url) and that the ring hasn't expired. */
typedef struct floor_connect_ring {
    char session[64];
    char ticket[96];
    char url[192];
    char kind[16];      /* "shell" or "command"; more may come */
    int cols, rows;
    char expires_at[40]; /* RFC 3339, UTC */
} floor_connect_ring_t;

/* What the outbox holds and has done since floor_outbox_init. */
typedef struct floor_outbox_stats {
    size_t queued;       /* readings waiting */
    size_t queued_bytes;
    uint32_t sent;       /* readings Floor acknowledged */
    uint32_t dropped_full; /* dropped for room, oldest first */
    uint32_t dropped_old;  /* dropped for being older than FLOOR_OUTBOX_MAX_AGE */
} floor_outbox_stats_t;

/* A firmware or model release offered to the device (retained on <project>/<device>/ota). */
typedef struct floor_ota_offer {
    char release[64];
    char target[48];
    char kind[16];      /* "firmware" or "model" */
    char version[64];
    char url[FLOOR_OTA_URL_MAX]; /* signed download link, valid 7 days */
    char sha256[65];    /* hex */
    char signature[128];/* base64 ECDSA P-256 over SHA-256, DER: check it with your built-in key */
    char key[64];       /* which signing key */
    int64_t size;
    int64_t offered_at;
} floor_ota_offer_t;

struct floor_device;

typedef struct floor_options {
    const char *url;          /* the project's address, "https://sl.floor.example" (no trailing /) */
    const char *project;      /* the project's slug */
    const char *hardware_id;  /* 1-64 of letters, digits, '.', '_', '-'; starts with a letter or digit */
    const char *claim_code;   /* optional: printed on the label */
    const char *certificate_chain; /* optional: PEM, the device's certificate first */
    const char *kind;         /* optional: the device type, which releases target */
    const char *firmware_version; /* optional */
    const char *const *subscribe; /* optional, NULL-ended: more subtopics, e.g. "app/display" */

    floor_transport_t transport;
    floor_signer_t signer;
    int64_t (*now)(void *user); /* unix seconds; before 2024 means the clock isn't set yet */
    /* Optional: unix milliseconds. Without it readings are stamped with `now` and, within one
     * second, a millisecond apart. */
    int64_t (*now_ms)(void *user);
    /* Optional: milliseconds since power-on, never set back while running (and counting through
     * deep sleep, if the outbox survives that). With it, readings taken before the clock is set
     * get their right time once it is; without it they're dropped. */
    int64_t (*uptime_ms)(void *user);

    /* Called from floor_handle_message. Any of them may be NULL. */
    void (*on_command)(struct floor_device *dev, const floor_command_t *cmd, void *user);
    void (*on_config)(struct floor_device *dev, const floor_desired_t *desired, void *user);
    /* `offer` is NULL when Floor withdraws or clears the offer. */
    void (*on_ota)(struct floor_device *dev, const floor_ota_offer_t *offer, void *user);
    /* Anything else under the device's topics (the subtopics you subscribed to). */
    void (*on_message)(struct floor_device *dev, const char *subtopic, const uint8_t *payload,
                       size_t len, void *user);
    /* Floor Connect rings. Set it only on a device that can run a shell: the SDK subscribes to
     * rings only when it's set. */
    void (*on_connect_ring)(struct floor_device *dev, const floor_connect_ring_t *ring, void *user);
    void *user;
} floor_options_t;

/* One device. Large (about 7 KB with the defaults): make it static, not on a small stack. */
typedef struct floor_device {
    floor_options_t opt;
    floor_status_t status;
    char device_id[40];
    char key_fingerprint[100];
    char token[FLOOR_TOKEN_MAX];
    char username[136];       /* <project>:<hardware id> */
    int64_t token_expires_at; /* unix seconds; 0 without a token */
    int connected;
    int http_status;          /* the last HTTP status */
    size_t prefix_len;        /* "<project>/<hardware id>/" */
    char topic[FLOOR_TOPIC_MAX];
    char url_buf[FLOOR_URL_MAX];
    char req[FLOOR_REQ_MAX];
    char resp[FLOOR_RESP_MAX];
    char assertion[512];
    floor_ota_offer_t ota;
    char org[64];             /* the Auth organization's slug, from the claim ("" when none) */
    int64_t renew_at;         /* when floor_tick renews the token (5-15 min before it ends) */
    uint32_t seed;            /* for jitter: differs between devices */
    unsigned attempts;        /* failed or short-lived connections since the last good one */
    int was_connected;        /* the last connection was up before it dropped */
    int64_t up_since;         /* when it came up (ms, floor_clock) */
    int64_t flush_after;      /* don't send the outbox's backlog before this (ms, floor_clock) */
    int64_t last_stamp;       /* the last "ts" given out, so no two readings share one */
    int unset;                /* the outbox has readings from before the clock was set */
    /* The outbox (floor_outbox_init): ",{reading},{reading}..." plus a spare byte, behind a
     * small header that says what's in it. */
    char *outbox;
    size_t outbox_cap, outbox_len, outbox_count;
    floor_outbox_stats_t outbox_stats;
    size_t batch_bytes;       /* how big the next batch may be */
    /* The batch waiting for its acknowledgment: the first fly_len bytes of the outbox. */
    int fly_id;
    size_t fly_len, fly_count;
    int64_t fly_since;
} floor_device_t;

/* Check the options and set the device up. Strings in `opt` must outlive the device. */
int floor_init(floor_device_t *dev, const floor_options_t *opt);

/* Claim the device (POST /v1/devices/claim): once, and again after a factory reset. Claiming
 * again with the same key is harmless. Sets dev->status, dev->device_id, dev->key_fingerprint. */
int floor_claim(floor_device_t *dev);

/* Get a device token (POST /v1/devices/token), good for an hour. FLOOR_ERR_PENDING means it
 * waits for approval: try again every few minutes. */
int floor_fetch_token(floor_device_t *dev);

/* Get a token if there's none or it ends within 5 minutes, connect to MQTT and subscribe to
 * cmd, config, ota and opt.subscribe. Desired settings and any release offer arrive at once. */
int floor_connect(floor_device_t *dev);

/* Call it often, a few times a second while the outbox has a backlog: it takes acknowledgments,
 * sends what waits, and 5 to 15 minutes before the token ends gets a new one and connects again
 * with it (the broker closes connections whose token ended). An error means the renewal failed;
 * the connection stays, and it's tried again half a minute to a minute later. */
int floor_tick(floor_device_t *dev);

/* Tell the SDK the MQTT connection dropped; call floor_connect again after
 * floor_retry_delay_ms. */
void floor_connection_lost(floor_device_t *dev);

/* How long to wait before the next floor_connect, in milliseconds, with jitter so a fleet
 * doesn't come back in lockstep: after a connection that was up drops, a random time up to
 * 5 s (floord restarted: everyone dropped at once); after a failed connect, 1 s doubling to
 * 60 s, each somewhere between half and all of it. A connection that lasted less than a minute
 * counts as both, since floord bans a device that keeps connecting. Call it once per drop. */
uint32_t floor_retry_delay_ms(floor_device_t *dev);

/* Keep telemetry in `buf` until Floor has it (4-16 KB is typical on an ESP32). Without it
 * floor_publish_telemetry sends at QoS 0 and fails with FLOOR_ERR_STATE offline. With it:
 *   - every reading gets "ts" (unix ms) unless it has one, and waits here, online too: a
 *     connection that just died still looks alive for up to a minute;
 *   - when it's full the oldest reading is dropped, and one that doesn't fit at all, or in
 *     FLOOR_BATCH_BYTES, is refused with FLOOR_ERR_TOO_BIG;
 *   - floor_publish_telemetry and floor_tick send what waits at QoS 1, one message in flight,
 *     several readings as one telemetry/batch. Readings leave the outbox once acknowledged (or
 *     once mqtt_publish returned 0: see floor_transport_t). A backlog starts a random 0-3 s
 *     after the connect.
 * What `buf` holds from before is kept if it's whole: put it in memory that survives deep sleep
 * or a reset (RTC_DATA_ATTR, RTC_NOINIT_ATTR) and so do the readings. Call it after
 * floor_init. */
int floor_outbox_init(floor_device_t *dev, void *buf, size_t cap);
floor_outbox_stats_t floor_outbox_stats(const floor_device_t *dev);
/* Take acknowledgments and send up to `max_batches` messages now (floor_tick calls it).
 * Returns how many went out. */
int floor_outbox_flush(floor_device_t *dev, int max_batches);

void floor_disconnect(floor_device_t *dev);

/* Hand every MQTT message your client receives to this. It calls on_command, on_config,
 * on_ota or on_message. Messages for other topics are ignored.
 *
 * Log what it returns when that isn't FLOOR_OK: the message was dropped. FLOOR_ERR_PROTOCOL
 * means a command, settings or offer that isn't in Floor's format (a command whose "id" is a
 * number, say), FLOOR_ERR_TOO_BIG one that didn't fit. The ESP-IDF port logs it for you. */
int floor_handle_message(floor_device_t *dev, const char *topic, const uint8_t *payload,
                         size_t len);

/* Publish under the device's own topics: subtopic "telemetry" goes to
 * <project>/<hardware id>/telemetry. The broker denies anything else. */
int floor_publish(floor_device_t *dev, const char *subtopic, const void *payload, size_t len,
                  int qos, int retain);

/* A JSON object of readings, e.g. {"temp_c":21.5}; may carry "ts" (unix seconds or ms, or
 * RFC 3339). With an outbox it's stamped with "ts" and kept until Floor has it
 * (floor_outbox_init): FLOOR_OK means kept. Without one it goes out at QoS 0. */
int floor_publish_telemetry(floor_device_t *dev, const char *json);

/* A JSON object for the console: rssi_dbm, uptime_s, free_heap_kb, temp_c... Once a minute. QoS 0. */
int floor_publish_health(floor_device_t *dev, const char *json);

/* Answer a command on cmd/ack. `result_json` is any JSON value, or NULL. */
int floor_ack_command(floor_device_t *dev, const char *command_id, const char *result_json);

/* Answer a command as failed, with a short reason. */
int floor_fail_command(floor_device_t *dev, const char *command_id, const char *error);

/* Report what the device now runs on state (retained): {"version":<v>,"config":<config_json>}. */
int floor_report_state(floor_device_t *dev, int64_t version, const char *config_json);

/* Report an update's progress on ota/status. `state` is "downloading", "installing",
 * "installed", "failed" or "rolled_back". `progress` is 0-100, or -1 to leave it out;
 * `version` goes with "installed", `error` with "failed" and "rolled_back" (else NULL). */
int floor_report_ota(floor_device_t *dev, const char *release, const char *state, int progress,
                     const char *version, const char *error);

const char *floor_strerror(int err);

/* ---- Helpers the SDK uses, for firmware too --------------------------------------------- */

/* SHA-256, e.g. to check a downloaded image against offer->sha256. */
typedef struct floor_sha256 {
    uint32_t h[8];
    uint64_t len;
    uint8_t block[64];
    size_t fill;
} floor_sha256_t;
void floor_sha256_init(floor_sha256_t *s);
void floor_sha256_update(floor_sha256_t *s, const void *data, size_t len);
void floor_sha256_final(floor_sha256_t *s, uint8_t out[32]);

/* Base64url without padding. Returns the length written (and NUL-terminates), or -1. */
int floor_base64url(const uint8_t *in, size_t len, char *out, size_t cap);

/* An ECDSA signature in DER (SEQUENCE of two INTEGERs) to R || S, 32 bytes each. */
int floor_der_to_raw(const uint8_t *der, size_t len, uint8_t rs[64]);

/* Validate a hardware ID the way Floor does. Returns 1 when it's good. */
int floor_valid_hardware_id(const char *id);

/* "2026-12-18T07:36:00.123Z" (or with "+05:00") in unix ms. Returns 0, or -1. */
int floor_parse_time(const char *s, int64_t *ms);

/* Whether two URLs have the same scheme, host and port (ws counts as http, wss as https). */
int floor_same_origin(const char *a, const char *b);

#ifdef __cplusplus
}
#endif

#endif /* FLOOR_H */
