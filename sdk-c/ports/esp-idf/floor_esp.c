#include "floor_esp.h"

#include <stdlib.h>
#include <string.h>
#include <sys/time.h>
#include <time.h>

#include "esp_crt_bundle.h"
#include "esp_http_client.h"
#include "esp_log.h"
#include "esp_sntp.h"
#include "esp_timer.h"
#include "nvs.h"

static const char *TAG = "floor";

#define CONNECTED_BIT BIT0
#define CLOSED_BIT BIT1
#define PUBLISHED_BIT BIT2

/* esp-mqtt forgets a publish that wasn't acknowledged in this time, and then doesn't tell of
 * its acknowledgment either (ms). */
#ifdef CONFIG_MQTT_OUTBOX_EXPIRED_TIMEOUT_MS
#define FORGOTTEN_MS CONFIG_MQTT_OUTBOX_EXPIRED_TIMEOUT_MS
#else
#define FORGOTTEN_MS 30000
#endif

/* Anything before 2024 is a clock that hasn't been set (ms). */
#define CLOCK_SET 1704067200000LL

/* Without a topic it only wakes floor_esp_poll: an acknowledgment, or the connection went. */
typedef struct {
    char *topic;
    uint8_t *payload;
    size_t len;
} inbound_t;

/* ---- HTTP ---------------------------------------------------------------------------------- */

static int http_post(void *ctx, const char *url, const char *body, size_t body_len, int *status,
                     char *resp, size_t resp_cap)
{
    esp_http_client_config_t cfg = {
        .url = url,
        .method = HTTP_METHOD_POST,
        .timeout_ms = 15000,
        .crt_bundle_attach = esp_crt_bundle_attach,
        .user_agent = "floor-device-c/" FLOOR_SDK_VERSION " esp-idf",
    };
    esp_http_client_handle_t c;
    int n = 0, got;
    (void)ctx;
    c = esp_http_client_init(&cfg);
    if (!c)
        return -1;
    esp_http_client_set_header(c, "Content-Type", "application/json");
    if (esp_http_client_open(c, (int)body_len) != ESP_OK ||
        esp_http_client_write(c, body, (int)body_len) != (int)body_len ||
        esp_http_client_fetch_headers(c) < 0) {
        esp_http_client_cleanup(c);
        return -1;
    }
    *status = esp_http_client_get_status_code(c);
    while ((size_t)n + 1 < resp_cap &&
           (got = esp_http_client_read(c, resp + n, (int)(resp_cap - 1 - (size_t)n))) > 0)
        n += got;
    resp[n] = '\0';
    esp_http_client_close(c);
    esp_http_client_cleanup(c);
    return 0;
}

/* ---- MQTT ---------------------------------------------------------------------------------- */

static void free_rx(floor_esp_t *esp)
{
    free(esp->rx_topic);
    free(esp->rx);
    esp->rx_topic = NULL;
    esp->rx = NULL;
    esp->rx_len = esp->rx_total = 0;
}

static void on_data(floor_esp_t *esp, esp_mqtt_event_handle_t e)
{
    inbound_t in;
    if (e->current_data_offset == 0) {
        free_rx(esp);
        if (e->total_data_len > FLOOR_ESP_RX_MAX || e->topic_len <= 0) {
            esp->dropped++;
            ESP_LOGW(TAG, "a %d-byte message is over FLOOR_ESP_RX_MAX; dropped", e->total_data_len);
            return;
        }
        esp->rx_topic = malloc((size_t)e->topic_len + 1);
        esp->rx = malloc((size_t)e->total_data_len + 1);
        if (!esp->rx_topic || !esp->rx) {
            free_rx(esp);
            esp->dropped++;
            return;
        }
        memcpy(esp->rx_topic, e->topic, (size_t)e->topic_len);
        esp->rx_topic[e->topic_len] = '\0';
        esp->rx_total = e->total_data_len;
    }
    if (!esp->rx || e->current_data_offset != esp->rx_len ||
        esp->rx_len + e->data_len > esp->rx_total)
        return; /* a piece of a message already dropped */
    memcpy(esp->rx + esp->rx_len, e->data, (size_t)e->data_len);
    esp->rx_len += e->data_len;
    if (esp->rx_len < esp->rx_total)
        return;
    in.topic = esp->rx_topic;
    in.payload = esp->rx;
    in.len = (size_t)esp->rx_len;
    if (xQueueSend(esp->inbox, &in, 0) != pdTRUE) {
        esp->dropped++;
        ESP_LOGW(TAG, "floor_esp_poll isn't keeping up; dropped a message on %s", in.topic);
        free_rx(esp);
        return;
    }
    /* The queue owns them now. */
    esp->rx_topic = NULL;
    esp->rx = NULL;
    esp->rx_len = esp->rx_total = 0;
}

static void wake(floor_esp_t *esp)
{
    inbound_t nothing = {0};
    xQueueSend(esp->inbox, &nothing, 0); /* a full queue wakes it as well */
}

static void on_event(void *arg, esp_event_base_t base, int32_t id, void *data)
{
    floor_esp_t *esp = (floor_esp_t *)arg;
    esp_mqtt_event_handle_t e = (esp_mqtt_event_handle_t)data;
    size_t i;
    (void)base;
    switch ((esp_mqtt_event_id_t)id) {
    case MQTT_EVENT_CONNECTED:
        xEventGroupSetBits(esp->events, CONNECTED_BIT);
        break;
    case MQTT_EVENT_DISCONNECTED:
    case MQTT_EVENT_ERROR:
        /* floor_esp_poll sees that CONNECTED_BIT is gone. */
        xEventGroupClearBits(esp->events, CONNECTED_BIT);
        xEventGroupSetBits(esp->events, CLOSED_BIT);
        wake(esp);
        break;
    case MQTT_EVENT_PUBLISHED:
        xSemaphoreTake(esp->lock, portMAX_DELAY);
        for (i = sizeof esp->acked / sizeof esp->acked[0] - 1; i > 0; i--)
            esp->acked[i] = esp->acked[i - 1];
        esp->acked[0] = e->msg_id;
        xSemaphoreGive(esp->lock);
        xEventGroupSetBits(esp->events, PUBLISHED_BIT);
        wake(esp);
        break;
    case MQTT_EVENT_DATA:
        on_data(esp, e);
        break;
    default:
        break;
    }
}

static void stop(floor_esp_t *esp)
{
    if (esp->mqtt) {
        esp_mqtt_client_stop(esp->mqtt);
        esp_mqtt_client_destroy(esp->mqtt);
        esp->mqtt = NULL;
    }
    /* Its task is gone: nothing of the old connection comes in any more. */
    memset(esp->acked, 0, sizeof esp->acked);
    xEventGroupClearBits(esp->events, CONNECTED_BIT | CLOSED_BIT | PUBLISHED_BIT);
}

static int mqtt_connect(void *ctx, const char *client_id, const char *username, const char *password)
{
    floor_esp_t *esp = (floor_esp_t *)ctx;
    EventBits_t bits;
    esp_mqtt_client_config_t cfg;
    memset(&cfg, 0, sizeof cfg);
    cfg.broker.address.uri = esp->mqtt_uri;
    cfg.broker.verification.crt_bundle_attach = esp_crt_bundle_attach;
    cfg.credentials.client_id = client_id;
    cfg.credentials.username = username;
    cfg.credentials.authentication.password = password;
    cfg.session.keepalive = 30;
    /* esp-mqtt sends a publish again when it isn't acknowledged within a second. On a TCP
     * connection that only adds load: floord acknowledges telemetry once it has stored it. */
    cfg.session.message_retransmit_timeout = 10 * FORGOTTEN_MS;
    /* The SDK decides when to connect again (a fresh token, with jitter). */
    cfg.network.disable_auto_reconnect = true;
    cfg.network.timeout_ms = 15000;
    cfg.buffer.size = 2048;
    cfg.buffer.out_size = FLOOR_BATCH_BYTES + 512;
    stop(esp);
    esp->mqtt = esp_mqtt_client_init(&cfg);
    if (!esp->mqtt)
        return -1;
    esp_mqtt_client_register_event(esp->mqtt, ESP_EVENT_ANY_ID, on_event, esp);
    if (esp_mqtt_client_start(esp->mqtt) != ESP_OK) {
        stop(esp);
        return -1;
    }
    bits = xEventGroupWaitBits(esp->events, CONNECTED_BIT | CLOSED_BIT, pdFALSE, pdFALSE,
                               pdMS_TO_TICKS(20000));
    if (!(bits & CONNECTED_BIT)) {
        stop(esp);
        return -1;
    }
    return 0;
}

static int mqtt_subscribe(void *ctx, const char *topic, int qos)
{
    floor_esp_t *esp = (floor_esp_t *)ctx;
    return esp->mqtt && esp_mqtt_client_subscribe(esp->mqtt, topic, qos) >= 0 ? 0 : -1;
}

static int was_acked(floor_esp_t *esp, int msg_id)
{
    size_t i;
    int found = 0;
    xSemaphoreTake(esp->lock, portMAX_DELAY);
    for (i = 0; i < sizeof esp->acked / sizeof esp->acked[0]; i++)
        if (esp->acked[i] == msg_id)
            found = 1;
    xSemaphoreGive(esp->lock);
    return found;
}

/* QoS 1 returns once the broker acknowledged it. QoS 0 returns once it's on its way. */
static int mqtt_publish(void *ctx, const char *topic, const void *payload, size_t len, int qos,
                        int retain)
{
    floor_esp_t *esp = (floor_esp_t *)ctx;
    TickType_t until = xTaskGetTickCount() + pdMS_TO_TICKS(10000);
    int id;
    if (!esp->mqtt || !(xEventGroupGetBits(esp->events) & CONNECTED_BIT))
        return -1;
    id = esp_mqtt_client_publish(esp->mqtt, topic, (const char *)payload, (int)len, qos, retain);
    if (id < 0)
        return -1;
    if (qos == 0)
        return 0;
    while (!was_acked(esp, id)) {
        TickType_t now = xTaskGetTickCount();
        if ((int32_t)(until - now) <= 0 || !(xEventGroupGetBits(esp->events) & CONNECTED_BIT))
            return -1;
        xEventGroupWaitBits(esp->events, PUBLISHED_BIT | CLOSED_BIT, pdTRUE, pdFALSE, until - now);
    }
    return 0;
}

/* The outbox's batches: not waiting for the acknowledgment here. */
static int mqtt_send(void *ctx, const char *topic, const void *payload, size_t len)
{
    floor_esp_t *esp = (floor_esp_t *)ctx;
    int id;
    if (!esp->mqtt || !(xEventGroupGetBits(esp->events) & CONNECTED_BIT))
        return -1;
    id = esp_mqtt_client_publish(esp->mqtt, topic, (const char *)payload, (int)len, 1, 0);
    esp->sent_at = xTaskGetTickCount();
    return id > 0 ? id : -1;
}

static int mqtt_acked(void *ctx, int id)
{
    floor_esp_t *esp = (floor_esp_t *)ctx;
    if (was_acked(esp, id))
        return 1;
    return xTaskGetTickCount() - esp->sent_at > pdMS_TO_TICKS(FORGOTTEN_MS + 1000) ? -1 : 0;
}

static void mqtt_disconnect(void *ctx)
{
    stop((floor_esp_t *)ctx);
}

void floor_esp_free(floor_esp_t *esp)
{
    inbound_t in;
    if (esp->mqtt)
        stop(esp);
    free_rx(esp);
    while (esp->inbox && xQueueReceive(esp->inbox, &in, 0) == pdTRUE) {
        free(in.topic);
        free(in.payload);
    }
    if (esp->events)
        vEventGroupDelete(esp->events);
    if (esp->inbox)
        vQueueDelete(esp->inbox);
    if (esp->lock)
        vSemaphoreDelete(esp->lock);
    memset(esp, 0, sizeof *esp);
}

int floor_esp_init(floor_esp_t *esp, floor_options_t *o, const char *mqtt_uri)
{
    if (!esp || !o || !mqtt_uri)
        return FLOOR_ERR_ARG;
    memset(esp, 0, sizeof *esp);
    esp->mqtt_uri = mqtt_uri;
    esp->events = xEventGroupCreate();
    esp->inbox = xQueueCreate(FLOOR_ESP_QUEUE + 2, sizeof(inbound_t)); /* and two wakes */
    esp->lock = xSemaphoreCreateMutex();
    if (!esp->events || !esp->inbox || !esp->lock) {
        floor_esp_free(esp);
        return FLOOR_ERR_TOO_BIG; /* not enough memory left */
    }
    o->transport.ctx = esp;
    o->transport.http_post = http_post;
    o->transport.mqtt_connect = mqtt_connect;
    o->transport.mqtt_subscribe = mqtt_subscribe;
    o->transport.mqtt_publish = mqtt_publish;
    o->transport.mqtt_disconnect = mqtt_disconnect;
    o->transport.mqtt_send = mqtt_send;
    o->transport.mqtt_acked = mqtt_acked;
    if (!o->now) {
        o->now = floor_esp_now;
        if (!o->now_ms)
            o->now_ms = floor_esp_now_ms;
    }
    if (!o->uptime_ms)
        o->uptime_ms = floor_esp_uptime_ms;
    return FLOOR_OK;
}

void floor_esp_poll(floor_esp_t *esp, floor_device_t *dev, int wait_ms)
{
    inbound_t in;
    TickType_t start = xTaskGetTickCount(), all = pdMS_TO_TICKS(wait_ms > 0 ? wait_ms : 0);
    TickType_t wait = all, spent;
    if (dev->connected)
        floor_tick(dev);
    while (xQueueReceive(esp->inbox, &in, wait) == pdTRUE) {
        if (in.topic) {
            int rc = floor_handle_message(dev, in.topic, in.payload, in.len);
            if (rc != FLOOR_OK)
                ESP_LOGW(TAG, "dropped a message on %s that isn't in Floor's format: %s", in.topic,
                         floor_strerror(rc));
            free(in.topic);
            free(in.payload);
            all = 0;
        } else if (!(xEventGroupGetBits(esp->events) & CONNECTED_BIT)) {
            all = 0;
        } else if (dev->connected) {
            floor_tick(dev); /* a batch was acknowledged: the next one can go */
        }
        spent = xTaskGetTickCount() - start;
        wait = spent < all ? all - spent : 0;
    }
    if (dev->connected && !(xEventGroupGetBits(esp->events) & CONNECTED_BIT)) {
        floor_connection_lost(dev);
        stop(esp);
        ESP_LOGW(TAG, "MQTT connection lost");
    }
}

/* ---- Key and clock ------------------------------------------------------------------------- */

int floor_esp_key_load_or_create(floor_mbedtls_key_t *key, const char *ns)
{
    nvs_handle_t h;
    uint8_t d[32];
    size_t len = sizeof d;
    esp_err_t e;
    int rc;
    if (nvs_open(ns ? ns : "floor", NVS_READWRITE, &h) != ESP_OK)
        return FLOOR_ERR_CRYPTO;
    e = nvs_get_blob(h, "key", d, &len);
    if (e == ESP_OK && len == sizeof d) {
        rc = floor_mbedtls_load(key, d);
    } else if (e != ESP_ERR_NVS_NOT_FOUND) {
        /* There is a key and it can't be read: a new one would lock the device out. */
        ESP_LOGE(TAG, "the device key can't be read: %s", esp_err_to_name(e));
        rc = FLOOR_ERR_CRYPTO;
    } else {
        rc = floor_mbedtls_generate(key, d);
        if (rc == FLOOR_OK && (nvs_set_blob(h, "key", d, sizeof d) != ESP_OK ||
                               nvs_commit(h) != ESP_OK)) {
            floor_mbedtls_free(key);
            rc = FLOOR_ERR_CRYPTO;
        }
        if (rc == FLOOR_OK)
            ESP_LOGI(TAG, "made a new device key");
    }
    memset(d, 0, sizeof d);
    nvs_close(h);
    return rc;
}

int floor_esp_key_erase(const char *ns)
{
    nvs_handle_t h;
    esp_err_t e;
    if (nvs_open(ns ? ns : "floor", NVS_READWRITE, &h) != ESP_OK)
        return FLOOR_ERR_CRYPTO;
    e = nvs_erase_key(h, "key");
    if (e == ESP_OK || e == ESP_ERR_NVS_NOT_FOUND)
        e = nvs_commit(h);
    nvs_close(h);
    return e == ESP_OK ? FLOOR_OK : FLOOR_ERR_CRYPTO;
}

int floor_esp_time_sync(const char *server, int timeout_ms)
{
    int waited = 0;
    floor_esp_uptime_ms(NULL); /* it looks at the clock as it was before this */
    if (!esp_sntp_enabled()) {
        esp_sntp_setoperatingmode(ESP_SNTP_OPMODE_POLL);
        esp_sntp_setservername(0, server ? server : "pool.ntp.org");
        esp_sntp_init();
    }
    while (floor_esp_now_ms(NULL) < CLOCK_SET) {
        if (waited >= timeout_ms)
            return FLOOR_ERR_TRANSPORT;
        vTaskDelay(pdMS_TO_TICKS(250));
        waited += 250;
    }
    return FLOOR_OK;
}

int64_t floor_esp_now(void *user)
{
    (void)user;
    return (int64_t)time(NULL);
}

int64_t floor_esp_now_ms(void *user)
{
    struct timeval tv;
    (void)user;
    gettimeofday(&tv, NULL);
    return (int64_t)tv.tv_sec * 1000 + tv.tv_usec / 1000;
}

int64_t floor_esp_uptime_ms(void *user)
{
    /* esp_timer starts over when it wakes from deep sleep. The system clock doesn't, and until
     * it's set it says how long ago the power came on. */
    static int64_t before = -1;
    int64_t now = floor_esp_now_ms(NULL), since = esp_timer_get_time() / 1000;
    (void)user;
    if (before < 0)
        before = now < CLOCK_SET && now > since ? now - since : 0;
    return before + since;
}
