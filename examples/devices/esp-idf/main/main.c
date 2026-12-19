/*
 * A Floor device on an ESP32: joins Wi-Fi, sets its clock, claims itself once, then keeps an
 * MQTT connection to Floor. It sends a reading every 10 s (kept in an outbox while offline and
 * sent in batches when it's back), health every minute, applies settings, answers commands and
 * reports release offers.
 */
#include <inttypes.h>
#include <stdio.h>
#include <string.h>

#include "esp_event.h"
#include "esp_log.h"
#include "esp_mac.h"
#include "esp_netif.h"
#include "esp_system.h"
#include "esp_timer.h"
#include "esp_wifi.h"
#include "freertos/FreeRTOS.h"
#include "freertos/event_groups.h"
#include "freertos/task.h"
#include "nvs_flash.h"

#include "floor/floor.h"
#include "floor/floor_json.h"
#include "floor_esp.h"
#include "floor_mbedtls.h"

static const char *TAG = "example";

static floor_esp_t esp;
static floor_mbedtls_key_t key;
static floor_device_t dev;
/* Readings kept while offline: about 100 readings of this example's size. Put it in RTC slow
 * memory (RTC_DATA_ATTR) to keep it through deep sleep. */
static char outbox[6144];
static char hardware_id[48];
static int interval_s = 10;

static EventGroupHandle_t wifi;
#define WIFI_UP BIT0

static void on_wifi(void *arg, esp_event_base_t base, int32_t id, void *data)
{
    (void)arg;
    (void)data;
    if (base == WIFI_EVENT && (id == WIFI_EVENT_STA_START || id == WIFI_EVENT_STA_DISCONNECTED)) {
        xEventGroupClearBits(wifi, WIFI_UP);
        esp_wifi_connect();
    } else if (base == IP_EVENT && id == IP_EVENT_STA_GOT_IP) {
        xEventGroupSetBits(wifi, WIFI_UP);
    }
}

static void wifi_start(void)
{
    wifi_init_config_t init = WIFI_INIT_CONFIG_DEFAULT();
    wifi_config_t cfg = {0};
    wifi = xEventGroupCreate();
    ESP_ERROR_CHECK(esp_netif_init());
    ESP_ERROR_CHECK(esp_event_loop_create_default());
    esp_netif_create_default_wifi_sta();
    ESP_ERROR_CHECK(esp_wifi_init(&init));
    ESP_ERROR_CHECK(esp_event_handler_register(WIFI_EVENT, ESP_EVENT_ANY_ID, on_wifi, NULL));
    ESP_ERROR_CHECK(esp_event_handler_register(IP_EVENT, IP_EVENT_STA_GOT_IP, on_wifi, NULL));
    strncpy((char *)cfg.sta.ssid, CONFIG_FLOOR_WIFI_SSID, sizeof cfg.sta.ssid - 1);
    strncpy((char *)cfg.sta.password, CONFIG_FLOOR_WIFI_PASSWORD, sizeof cfg.sta.password - 1);
    ESP_ERROR_CHECK(esp_wifi_set_mode(WIFI_MODE_STA));
    ESP_ERROR_CHECK(esp_wifi_set_config(WIFI_IF_STA, &cfg));
    ESP_ERROR_CHECK(esp_wifi_start());
}

static void on_command(floor_device_t *d, const floor_command_t *cmd, void *user)
{
    (void)user;
    ESP_LOGI(TAG, "command %s %.*s", cmd->name, (int)cmd->args_len, cmd->args);
    if (strcmp(cmd->name, "ping") == 0)
        floor_ack_command(d, cmd->id, "\"pong\"");
    else if (strcmp(cmd->name, "reboot") == 0) {
        floor_ack_command(d, cmd->id, NULL);
        vTaskDelay(pdMS_TO_TICKS(500));
        esp_restart();
    } else
        floor_fail_command(d, cmd->id, "unknown command");
}

static void on_config(floor_device_t *d, const floor_desired_t *desired, void *user)
{
    floor_json_value_t v;
    int64_t n;
    char running[64];
    (void)user;
    if (floor_json_find(desired->config, desired->config_len, "telemetry_interval_s", &v) == 1 &&
        floor_json_int(&v, &n) == 0 && n >= 1 && n <= 3600)
        interval_s = (int)n;
    snprintf(running, sizeof running, "{\"telemetry_interval_s\":%d}", interval_s);
    floor_report_state(d, desired->version, running);
}

static void on_ota(floor_device_t *d, const floor_ota_offer_t *offer, void *user)
{
    (void)user;
    if (!offer)
        return;
    /* Download offer->url with esp_https_ota into the spare slot, check offer->sha256 and the
     * signature with floor_mbedtls_verify_digest and your release key, then reboot into it.
     * This example only says it can't. */
    ESP_LOGI(TAG, "release %s offered (%s %s, %" PRId64 " bytes)", offer->release, offer->kind,
             offer->version, offer->size);
    floor_report_ota(d, offer->release, "failed", -1, NULL, "this example doesn't install updates");
}

void app_main(void)
{
    floor_options_t o;
    uint8_t mac[6];
    int rc;
    int64_t next_reading = 0, next_health = 0;

    esp_err_t e = nvs_flash_init();
    if (e == ESP_ERR_NVS_NO_FREE_PAGES || e == ESP_ERR_NVS_NEW_VERSION_FOUND) {
        ESP_ERROR_CHECK(nvs_flash_erase());
        e = nvs_flash_init();
    }
    ESP_ERROR_CHECK(e);
    wifi_start();
    xEventGroupWaitBits(wifi, WIFI_UP, pdFALSE, pdTRUE, portMAX_DELAY);
    if (floor_esp_time_sync("pool.ntp.org", 30000) != FLOOR_OK)
        ESP_LOGW(TAG, "no clock yet; tokens will be refused until it's set");

    esp_read_mac(mac, ESP_MAC_WIFI_STA);
    snprintf(hardware_id, sizeof hardware_id, "%s%02X%02X%02X%02X%02X%02X",
             CONFIG_FLOOR_HARDWARE_ID_PREFIX, mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]);
    if (floor_esp_key_load_or_create(&key, NULL) != FLOOR_OK) {
        ESP_LOGE(TAG, "no device key");
        return;
    }

    memset(&o, 0, sizeof o);
    o.url = CONFIG_FLOOR_URL;
    o.project = CONFIG_FLOOR_PROJECT;
    o.hardware_id = hardware_id;
    o.claim_code = CONFIG_FLOOR_CLAIM_CODE[0] ? CONFIG_FLOOR_CLAIM_CODE : NULL;
    o.kind = CONFIG_FLOOR_DEVICE_TYPE;
    o.firmware_version = "example-0.2.0";
    o.signer = floor_mbedtls_signer(&key);
    o.on_command = on_command;
    o.on_config = on_config;
    o.on_ota = on_ota;
    floor_esp_init(&esp, &o, CONFIG_FLOOR_MQTT_URI);
    if ((rc = floor_init(&dev, &o)) != FLOOR_OK) {
        ESP_LOGE(TAG, "init: %s", floor_strerror(rc));
        return;
    }
    floor_outbox_init(&dev, outbox, sizeof outbox);

    /* Claim (harmless when it's already claimed). Show the fingerprint so an operator can
     * check it before letting a device without a claim code in. */
    while ((rc = floor_claim(&dev)) != FLOOR_OK) {
        ESP_LOGW(TAG, "claim: %s (HTTP %d)", floor_strerror(rc), dev.http_status);
        if (rc == FLOOR_ERR_REFUSED || rc == FLOOR_ERR_CONFLICT)
            return;
        vTaskDelay(pdMS_TO_TICKS(floor_retry_delay_ms(&dev)));
    }
    ESP_LOGI(TAG, "%s claimed, %s, key %s%s%s", hardware_id,
             dev.status == FLOOR_ACTIVE ? "active" : "waiting for approval", dev.key_fingerprint,
             dev.org[0] ? ", organization " : "", dev.org);

    for (;;) {
        int64_t now = esp_timer_get_time() / 1000000;
        if (!dev.connected) {
            rc = floor_connect(&dev);
            if (rc == FLOOR_ERR_PENDING) {
                ESP_LOGI(TAG, "waiting for approval");
                vTaskDelay(pdMS_TO_TICKS(120000));
                continue;
            }
            if (rc == FLOOR_ERR_REVOKED) {
                ESP_LOGE(TAG, "revoked: claim again after a factory reset");
                return;
            }
            if (rc != FLOOR_OK) {
                uint32_t wait = floor_retry_delay_ms(&dev);
                ESP_LOGW(TAG, "connect: %s; again in %" PRIu32 " ms", floor_strerror(rc), wait);
                vTaskDelay(pdMS_TO_TICKS(wait));
                continue;
            }
            ESP_LOGI(TAG, "connected; %u readings wait in the outbox",
                     (unsigned)floor_outbox_stats(&dev).queued);
        }
        /* Readings go out, or into the outbox while offline. */
        if (now >= next_reading) {
            char r[96];
            snprintf(r, sizeof r, "{\"temp_c\":%.1f,\"uptime_s\":%" PRId64 "}",
                     20.0 + (double)(now % 50) / 10.0, now);
            floor_publish_telemetry(&dev, r);
            next_reading = now + interval_s;
        }
        if (now >= next_health && dev.connected) {
            char h[160];
            floor_outbox_stats_t st = floor_outbox_stats(&dev);
            snprintf(h, sizeof h,
                     "{\"uptime_s\":%" PRId64 ",\"free_heap_kb\":%" PRIu32
                     ",\"outbox\":%u,\"outbox_dropped\":%" PRIu32 "}",
                     now, esp_get_free_heap_size() / 1024, (unsigned)st.queued,
                     st.dropped_full + st.dropped_old);
            floor_publish_health(&dev, h);
            next_health = now + 60;
        }
        floor_esp_poll(&esp, &dev, 500);
    }
}
