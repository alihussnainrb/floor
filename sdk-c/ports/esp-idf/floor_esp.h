/*
 * Floor's C SDK on ESP-IDF 5.x (ESP32, -S3, -C3, -C6): the transport (esp_http_client and
 * esp-mqtt, TLS checked against ESP-IDF's certificate bundle), the device key in NVS, and the
 * clock from SNTP.
 *
 *     static floor_esp_t esp;
 *     static floor_mbedtls_key_t key;
 *     static floor_device_t dev;
 *     static char outbox[8192];
 *
 *     floor_esp_key_load_or_create(&key, NULL);           // NVS "floor"/"key"
 *     floor_esp_time_sync("pool.ntp.org", 30000);         // the token needs a true clock
 *     floor_options_t o = { .url = "https://app.usefloor.dev", .project = "sl", ... };
 *     floor_esp_init(&esp, &o, "mqtts://app.usefloor.dev:8883");
 *     o.signer = floor_mbedtls_signer(&key);
 *     floor_init(&dev, &o);
 *     floor_outbox_init(&dev, outbox, sizeof outbox);
 *     floor_claim(&dev);
 *     for (int64_t next_try = 0;;) {
 *         if (!dev.connected && floor_esp_uptime_ms(NULL) >= next_try &&
 *             floor_connect(&dev) != FLOOR_OK)
 *             next_try = floor_esp_uptime_ms(NULL) + floor_retry_delay_ms(&dev);
 *         ... take readings, connected or not: floor_publish_telemetry keeps them ...
 *         int was = dev.connected;
 *         floor_esp_poll(&esp, &dev, 1000);   // messages, drops, and floor_tick
 *         if (was && !dev.connected)
 *             next_try = floor_esp_uptime_ms(NULL) + floor_retry_delay_ms(&dev);
 *     }
 *
 * esp-mqtt runs its own task; floor_esp_poll hands what it heard to the SDK in your task, so
 * every SDK call stays in one task.
 */
#ifndef FLOOR_ESP_H
#define FLOOR_ESP_H

#include "floor/floor.h"
#include "floor_mbedtls.h"

#include "freertos/FreeRTOS.h"
#include "freertos/event_groups.h"
#include "freertos/queue.h"
#include "freertos/semphr.h"
#include "mqtt_client.h"

#ifdef __cplusplus
extern "C" {
#endif

#ifndef FLOOR_ESP_RX_MAX
#define FLOOR_ESP_RX_MAX 4096 /* the biggest message from Floor kept (a release offer is ~1.5 KB) */
#endif
#ifndef FLOOR_ESP_QUEUE
#define FLOOR_ESP_QUEUE 8 /* messages waiting for floor_esp_poll */
#endif

typedef struct floor_esp {
    esp_mqtt_client_handle_t mqtt;
    const char *mqtt_uri;
    EventGroupHandle_t events;
    QueueHandle_t inbox;
    SemaphoreHandle_t lock;
    int acked[8];          /* msg ids esp-mqtt reported as published (QoS 1 PUBACK) */
    TickType_t sent_at;    /* when the outbox's last batch was handed to esp-mqtt */
    /* A message arriving in pieces (MQTT_EVENT_DATA with an offset). */
    char *rx_topic;
    uint8_t *rx;
    int rx_len, rx_total;
    uint32_t dropped;      /* messages too big, or the queue was full */
} floor_esp_t;

/* Fill o->transport and the clocks for ESP-IDF. `mqtt_uri` is the broker: "mqtts://<host>:8883", or
 * "wss://<host>/mqtt" where only HTTPS gets out. Call before floor_init, once, and check what it
 * returns: FLOOR_ERR_TOO_BIG when there isn't enough memory left. */
int floor_esp_init(floor_esp_t *esp, floor_options_t *o, const char *mqtt_uri);

/* Close the connection and give back what floor_esp_init made. */
void floor_esp_free(floor_esp_t *esp);

/* Hand what esp-mqtt heard to the SDK (floor_handle_message), tell it of a dropped connection
 * (floor_connection_lost), and run floor_tick. Waits up to `wait_ms` for a message, sending the
 * outbox's backlog meanwhile. */
void floor_esp_poll(floor_esp_t *esp, floor_device_t *dev, int wait_ms);

/* The device key, kept in NVS (namespace `ns`, NULL for "floor"; key "key"): made on first
 * boot, loaded after. nvs_flash_init must have run. When it returns ESP_ERR_NVS_NO_FREE_PAGES or
 * ESP_ERR_NVS_NEW_VERSION_FOUND, don't erase the flash as many examples do: that throws away the
 * key, and Floor doesn't let the same hardware ID in with another one. */
int floor_esp_key_load_or_create(floor_mbedtls_key_t *key, const char *ns);

/* Erase the key (factory reset): the device claims again with a new one. */
int floor_esp_key_erase(const char *ns);

/* Start SNTP with `server` and wait up to `timeout_ms` for the clock. Returns FLOOR_OK once
 * it's set. Floor refuses a token assertion from a clock more than a minute off. */
int floor_esp_time_sync(const char *server, int timeout_ms);

/* opt.now, opt.now_ms and opt.uptime_ms for ESP-IDF (floor_esp_init sets them): the system
 * clock in unix seconds and ms, and the time since power-on, deep sleep included. */
int64_t floor_esp_now(void *user);
int64_t floor_esp_now_ms(void *user);
int64_t floor_esp_uptime_ms(void *user);

#ifdef __cplusplus
}
#endif

#endif /* FLOOR_ESP_H */
