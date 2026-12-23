#include "FloorDevice.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "esp_log.h"
#include "esp_mac.h"
#include "esp_timer.h"
#include "nvs_flash.h"

static const char *TAG = "floor";

static uint32_t now_ms()
{
    return (uint32_t)(esp_timer_get_time() / 1000);
}

/* ---- Commands and settings ------------------------------------------------------------------ */

static bool find(const char *json, size_t len, const char *key, floor_json_value_t &v)
{
    return floor_json_find(json, len, key, &v) == 1;
}

bool FloorCommand::is(const char *name) const
{
    return strcmp(cmd_->name, name) == 0;
}

bool FloorCommand::arg(const char *key, int64_t &out) const
{
    floor_json_value_t v;
    return find(cmd_->args, cmd_->args_len, key, v) && floor_json_int(&v, &out) == 0;
}

bool FloorCommand::arg(const char *key, double &out) const
{
    floor_json_value_t v;
    return find(cmd_->args, cmd_->args_len, key, v) && floor_json_double(&v, &out) == 0;
}

bool FloorCommand::arg(const char *key, bool &out) const
{
    floor_json_value_t v;
    int b = 0;
    if (!find(cmd_->args, cmd_->args_len, key, v) || floor_json_bool(&v, &b) != 0)
        return false;
    out = b != 0;
    return true;
}

bool FloorCommand::arg(const char *key, char *out, size_t cap) const
{
    floor_json_value_t v;
    return find(cmd_->args, cmd_->args_len, key, v) && floor_json_string(&v, out, cap) == 0;
}

bool FloorCommand::ack(const char *resultJson)
{
    return floor_ack_command(dev_, cmd_->id, resultJson) == FLOOR_OK;
}

bool FloorCommand::fail(const char *reason)
{
    return floor_fail_command(dev_, cmd_->id, reason) == FLOOR_OK;
}

bool FloorSettings::get(const char *key, int64_t &out) const
{
    floor_json_value_t v;
    return find(d_->config, d_->config_len, key, v) && floor_json_int(&v, &out) == 0;
}

bool FloorSettings::get(const char *key, double &out) const
{
    floor_json_value_t v;
    return find(d_->config, d_->config_len, key, v) && floor_json_double(&v, &out) == 0;
}

bool FloorSettings::get(const char *key, bool &out) const
{
    floor_json_value_t v;
    int b = 0;
    if (!find(d_->config, d_->config_len, key, v) || floor_json_bool(&v, &b) != 0)
        return false;
    out = b != 0;
    return true;
}

bool FloorSettings::get(const char *key, char *out, size_t cap) const
{
    floor_json_value_t v;
    return find(d_->config, d_->config_len, key, v) && floor_json_string(&v, out, cap) == 0;
}

bool FloorSettings::reportApplied()
{
    /* The settings object isn't NUL-terminated where it sits: copy it. */
    char *copy = (char *)malloc(d_->config_len + 1);
    bool ok;
    if (!copy)
        return false;
    memcpy(copy, d_->config, d_->config_len);
    copy[d_->config_len] = '\0';
    ok = floor_report_state(dev_, d_->version, copy) == FLOOR_OK;
    free(copy);
    return ok;
}

bool FloorSettings::report(const char *runningJson)
{
    return floor_report_state(dev_, d_->version, runningJson) == FLOOR_OK;
}

/* ---- The device ----------------------------------------------------------------------------- */

FloorDevice::FloorDevice(const char *url, const char *mqttUri, const char *project,
                         const char *hardwareId)
    : url_(url), mqttUri_(mqttUri), project_(project)
{
    hwid_[0] = '\0';
    if (hardwareId)
        snprintf(hwid_, sizeof hwid_, "%s", hardwareId);
    memset(&dev_, 0, sizeof dev_);
}

FloorDevice &FloorDevice::claimCode(const char *code)
{
    claimCode_ = code && *code ? code : nullptr;
    return *this;
}

FloorDevice &FloorDevice::kind(const char *deviceType)
{
    kind_ = deviceType;
    return *this;
}

FloorDevice &FloorDevice::firmwareVersion(const char *version)
{
    firmware_ = version;
    return *this;
}

FloorDevice &FloorDevice::outbox(size_t bytes)
{
    outboxBytes_ = bytes;
    return *this;
}

FloorDevice &FloorDevice::outbox(void *memory, size_t bytes)
{
    outbox_ = memory;
    outboxBytes_ = bytes;
    return *this;
}

FloorDevice &FloorDevice::ntpServer(const char *server)
{
    ntp_ = server;
    return *this;
}

FloorDevice &FloorDevice::onCommand(std::function<void(FloorCommand &)> cb)
{
    onCommand_ = cb;
    return *this;
}

FloorDevice &FloorDevice::onSettings(std::function<void(FloorSettings &)> cb)
{
    onSettings_ = cb;
    return *this;
}

FloorDevice &FloorDevice::onRelease(std::function<void(const floor_ota_offer_t *)> cb)
{
    onRelease_ = cb;
    return *this;
}

FloorDevice &FloorDevice::onMessage(std::function<void(const char *, const uint8_t *, size_t)> cb)
{
    onMessage_ = cb;
    return *this;
}

FloorDevice &FloorDevice::subscribe(const char *subtopic)
{
    if (nsubs_ < 4)
        subs_[nsubs_++] = subtopic;
    return *this;
}

void FloorDevice::commandThunk(floor_device_t *dev, const floor_command_t *cmd, void *user)
{
    FloorDevice *self = static_cast<FloorDevice *>(user);
    FloorCommand c(dev, cmd);
    if (self->onCommand_)
        self->onCommand_(c);
    else
        c.fail("this device takes no commands");
}

void FloorDevice::configThunk(floor_device_t *dev, const floor_desired_t *d, void *user)
{
    FloorDevice *self = static_cast<FloorDevice *>(user);
    FloorSettings s(dev, d);
    if (self->onSettings_)
        self->onSettings_(s);
    else
        s.reportApplied();
}

void FloorDevice::otaThunk(floor_device_t *, const floor_ota_offer_t *offer, void *user)
{
    FloorDevice *self = static_cast<FloorDevice *>(user);
    if (self->onRelease_)
        self->onRelease_(offer);
}

void FloorDevice::messageThunk(floor_device_t *, const char *sub, const uint8_t *p, size_t n,
                               void *user)
{
    FloorDevice *self = static_cast<FloorDevice *>(user);
    if (self->onMessage_)
        self->onMessage_(sub, p, n);
}

bool FloorDevice::begin()
{
    floor_options_t o;
    esp_err_t e;
    if (begun_)
        return true;
    if (ready_)
        return claim();
    /* Not erased when that fails: the device key is in there, and Floor doesn't let the same
     * hardware ID in with another one. */
    e = nvs_flash_init();
    if (e != ESP_OK) {
        ESP_LOGE(TAG, "NVS, where the device key is, can't be read: %s", esp_err_to_name(e));
        lastError_ = FLOOR_ERR_CRYPTO;
        return false;
    }
    if (!hwid_[0]) {
        uint8_t mac[6];
        esp_read_mac(mac, ESP_MAC_WIFI_STA);
        snprintf(hwid_, sizeof hwid_, "ESP32-%02X%02X%02X%02X%02X%02X", mac[0], mac[1], mac[2],
                 mac[3], mac[4], mac[5]);
    }
    if ((lastError_ = floor_esp_key_load_or_create(&key_, nullptr)) != FLOOR_OK) {
        ESP_LOGE(TAG, "no device key: %s", floor_strerror(lastError_));
        return false;
    }
    if (floor_esp_time_sync(ntp_, 30000) != FLOOR_OK)
        ESP_LOGW(TAG, "the clock isn't set yet: Floor refuses tokens until it is");

    memset(&o, 0, sizeof o);
    o.url = url_;
    o.project = project_;
    o.hardware_id = hwid_;
    o.claim_code = claimCode_;
    o.kind = kind_;
    o.firmware_version = firmware_;
    o.subscribe = nsubs_ ? subs_ : nullptr;
    o.signer = floor_mbedtls_signer(&key_);
    o.on_command = commandThunk;
    o.on_config = configThunk;
    o.on_ota = otaThunk;
    o.on_message = messageThunk;
    o.user = this;
    if (!outbox_ && outboxBytes_)
        outbox_ = malloc(outboxBytes_);
    if (!outbox_ && outboxBytes_) {
        ESP_LOGE(TAG, "no memory for an outbox of %u bytes", (unsigned)outboxBytes_);
        lastError_ = FLOOR_ERR_TOO_BIG;
        return false;
    }
    if ((lastError_ = floor_esp_init(&esp_, &o, mqttUri_)) != FLOOR_OK) {
        ESP_LOGE(TAG, "init: %s", floor_strerror(lastError_));
        return false;
    }
    if ((lastError_ = floor_init(&dev_, &o)) != FLOOR_OK ||
        (outboxBytes_ &&
         (lastError_ = floor_outbox_init(&dev_, outbox_, outboxBytes_)) != FLOOR_OK)) {
        ESP_LOGE(TAG, "init: %s", floor_strerror(lastError_));
        floor_esp_free(&esp_);
        return false;
    }
    ready_ = true;
    return claim();
}

bool FloorDevice::claim()
{
    /* Harmless when it's claimed already. A network error is retried by loop(). */
    lastError_ = floor_claim(&dev_);
    if (lastError_ == FLOOR_ERR_REFUSED || lastError_ == FLOOR_ERR_CONFLICT) {
        ESP_LOGE(TAG, "claim refused: %s", floor_strerror(lastError_));
        return false;
    }
    if (lastError_ == FLOOR_OK)
        ESP_LOGI(TAG, "%s claimed (%s), key %s", hwid_,
                 dev_.status == FLOOR_ACTIVE ? "active" : "waiting for approval",
                 dev_.key_fingerprint);
    begun_ = true;
    return true;
}

void FloorDevice::loop()
{
    if (!begun_)
        return;
    if (!dev_.connected) {
        if ((int32_t)(now_ms() - nextTryMs_) < 0)
            return;
        if (dev_.status == FLOOR_UNCLAIMED &&
            (lastError_ = floor_claim(&dev_)) != FLOOR_OK) {
            nextTryMs_ = now_ms() + floor_retry_delay_ms(&dev_);
            return;
        }
        lastError_ = floor_connect(&dev_);
        if (lastError_ == FLOOR_ERR_PENDING) {
            nextTryMs_ = now_ms() + 120000;
            return;
        }
        if (lastError_ != FLOOR_OK) {
            uint32_t wait = floor_retry_delay_ms(&dev_);
            ESP_LOGW(TAG, "connect: %s; again in %u ms", floor_strerror(lastError_),
                     (unsigned)wait);
            nextTryMs_ = now_ms() + wait;
            return;
        }
        ESP_LOGI(TAG, "connected to Floor");
    }
    floor_esp_poll(&esp_, &dev_, 0);
    if (!dev_.connected)
        nextTryMs_ = now_ms() + floor_retry_delay_ms(&dev_);
}

bool FloorDevice::telemetry(const char *json)
{
    lastError_ = floor_publish_telemetry(&dev_, json);
    return lastError_ == FLOOR_OK;
}

bool FloorDevice::health(const char *json)
{
    lastError_ = floor_publish_health(&dev_, json);
    return lastError_ == FLOOR_OK;
}

bool FloorDevice::publish(const char *subtopic, const char *payload, int qos, bool retain)
{
    lastError_ = floor_publish(&dev_, subtopic, payload, strlen(payload), qos, retain ? 1 : 0);
    return lastError_ == FLOOR_OK;
}

bool FloorDevice::reportRelease(const char *release, const char *state, int progress,
                                const char *version, const char *error)
{
    lastError_ = floor_report_ota(&dev_, release, state, progress, version, error);
    return lastError_ == FLOOR_OK;
}

bool FloorDevice::resetKey()
{
    if (dev_.connected)
        floor_disconnect(&dev_);
    return floor_esp_key_erase(nullptr) == FLOOR_OK;
}
