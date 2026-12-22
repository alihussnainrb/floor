/*
 * Floor on an ESP32 with the Arduino core (3.x).
 *
 *     #include <WiFi.h>
 *     #include <FloorDevice.h>
 *
 *     FloorDevice device("https://sl.usefloor.dev", "mqtts://sl.usefloor.dev:8883", "sl");
 *
 *     void setup() {
 *       WiFi.begin("ssid", "password");
 *       while (WiFi.status() != WL_CONNECTED) delay(250);
 *       device.claimCode("K4M7-77Q2-X9AB").kind("sl-sensor").firmwareVersion("1.0.0");
 *       device.onCommand([](FloorCommand &cmd) {
 *         if (cmd.is("ping")) cmd.ack("\"pong\""); else cmd.fail("unknown command");
 *       });
 *       device.begin();         // key, clock, claim
 *     }
 *
 *     void loop() {
 *       static uint32_t last = 0;
 *       device.loop();          // connects (with backoff), hears Floor, sends what waits
 *       if (millis() - last >= 10000) {
 *         last = millis();
 *         device.telemetry("{\"temp_c\":21.5}");  // kept until Floor has it
 *       }
 *       delay(10);
 *     }
 *
 * The hardware ID is "ESP32-" and the Wi-Fi MAC address unless you give one. The device key is
 * made on first boot and kept in NVS; resetKey() forgets it (factory reset). Don't erase NVS
 * otherwise: Floor doesn't let the same hardware ID in with another key.
 */
#pragma once

#include <functional>
#include <stddef.h>
#include <stdint.h>

extern "C" {
#include "floor/floor.h"
#include "floor/floor_json.h"
#include "floor_esp.h"
#include "floor_mbedtls.h"
}

/* A command from Floor. Answer it once, with ack or fail. */
class FloorCommand {
public:
    FloorCommand(floor_device_t *dev, const floor_command_t *cmd) : dev_(dev), cmd_(cmd) {}
    const char *id() const { return cmd_->id; }
    const char *name() const { return cmd_->name; }
    bool is(const char *name) const;
    /* Its arguments, raw JSON ("null" when none), and readers for one of them. */
    const char *args() const { return cmd_->args; }
    size_t argsLength() const { return cmd_->args_len; }
    bool arg(const char *key, int64_t &out) const;
    bool arg(const char *key, double &out) const;
    bool arg(const char *key, bool &out) const;
    bool arg(const char *key, char *out, size_t cap) const;
    /* `resultJson` is any JSON value ("\"done\"", "{\"on\":true}"), or nullptr. */
    bool ack(const char *resultJson = nullptr);
    bool fail(const char *reason);

private:
    floor_device_t *dev_;
    const floor_command_t *cmd_;
};

/* The desired settings: read them, apply them, then report what runs. */
class FloorSettings {
public:
    FloorSettings(floor_device_t *dev, const floor_desired_t *d) : dev_(dev), d_(d) {}
    int64_t version() const { return d_->version; }
    const char *json() const { return d_->config; }
    size_t length() const { return d_->config_len; }
    bool get(const char *key, int64_t &out) const;
    bool get(const char *key, double &out) const;
    bool get(const char *key, bool &out) const;
    bool get(const char *key, char *out, size_t cap) const;
    /* Report what the device now runs: all of the desired settings, or `runningJson`. */
    bool reportApplied();
    bool report(const char *runningJson);

private:
    floor_device_t *dev_;
    const floor_desired_t *d_;
};

class FloorDevice {
public:
    /* `url` is the project's address ("https://<project>.usefloor.dev"), or the public URL of a
     * Floor you run yourself; `mqttUri` the broker there ("mqtts://<host>:8883", or
     * "wss://<host>/mqtt" where only HTTPS gets out); `hardwareId` nullptr for ESP32-<MAC>. */
    FloorDevice(const char *url, const char *mqttUri, const char *project,
                const char *hardwareId = nullptr);

    FloorDevice &claimCode(const char *code);
    FloorDevice &kind(const char *deviceType);
    FloorDevice &firmwareVersion(const char *version);
    /* Keep up to `bytes` of telemetry until Floor has it (4096 by default; 0 for none). Give it
     * memory that outlives deep sleep (RTC_DATA_ATTR static char box[4096]) and so do the
     * readings. */
    FloorDevice &outbox(size_t bytes);
    FloorDevice &outbox(void *memory, size_t bytes);
    FloorDevice &ntpServer(const char *server);

    FloorDevice &onCommand(std::function<void(FloorCommand &)> cb);
    FloorDevice &onSettings(std::function<void(FloorSettings &)> cb);
    /* A release offered (offer != nullptr) or withdrawn (nullptr). */
    FloorDevice &onRelease(std::function<void(const floor_ota_offer_t *)> cb);
    /* Messages on other subtopics you subscribe to (subscribe() before begin()). */
    FloorDevice &onMessage(std::function<void(const char *subtopic, const uint8_t *, size_t)> cb);
    FloorDevice &subscribe(const char *subtopic);

    /* Load or make the key, set the clock (waits up to 30 s), claim. False when it can't go on:
     * no key, no memory or a refused claim (see lastError()). Calling it again tries again. */
    bool begin();
    /* Call often: connects when it's time (after a jittered backoff, without blocking the
     * wait), hands Floor's messages to your callbacks, sends what the outbox holds and renews
     * the token. */
    void loop();

    /* JSON object of readings; stamped with "ts". True once it's in the outbox, where it stays
     * until Floor has it. */
    bool telemetry(const char *json);
    /* JSON object for the console: rssi_dbm, uptime_s, free_heap_kb, temp_c... */
    bool health(const char *json);
    bool publish(const char *subtopic, const char *payload, int qos = 0, bool retain = false);
    bool reportRelease(const char *release, const char *state, int progress = -1,
                       const char *version = nullptr, const char *error = nullptr);

    bool connected() const { return dev_.connected != 0; }
    bool waitingForApproval() const { return dev_.status == FLOOR_PENDING; }
    const char *hardwareId() const { return hwid_; }
    /* Show it on the serial console or a display: operators compare it before letting in a
     * device that has no claim code. */
    const char *keyFingerprint() const { return dev_.key_fingerprint; }
    /* The Auth organization the device belongs to ("" when none). */
    const char *organization() const { return dev_.org; }
    floor_outbox_stats_t outboxStats() const { return floor_outbox_stats(&dev_); }
    int lastError() const { return lastError_; }
    const char *lastErrorText() const { return floor_strerror(lastError_); }
    floor_device_t *raw() { return &dev_; }

    /* Factory reset: forget the key. The device claims again (as new) on the next begin(). */
    bool resetKey();

private:
    bool claim();
    static void commandThunk(floor_device_t *, const floor_command_t *, void *);
    static void configThunk(floor_device_t *, const floor_desired_t *, void *);
    static void otaThunk(floor_device_t *, const floor_ota_offer_t *, void *);
    static void messageThunk(floor_device_t *, const char *, const uint8_t *, size_t, void *);

    const char *url_, *mqttUri_, *project_, *claimCode_ = nullptr, *kind_ = nullptr,
                                            *firmware_ = nullptr, *ntp_ = "pool.ntp.org";
    char hwid_[48];
    const char *subs_[5] = {nullptr, nullptr, nullptr, nullptr, nullptr};
    int nsubs_ = 0;
    size_t outboxBytes_ = 4096;
    void *outbox_ = nullptr;
    std::function<void(FloorCommand &)> onCommand_;
    std::function<void(FloorSettings &)> onSettings_;
    std::function<void(const floor_ota_offer_t *)> onRelease_;
    std::function<void(const char *, const uint8_t *, size_t)> onMessage_;
    floor_esp_t esp_;
    floor_mbedtls_key_t key_;
    floor_device_t dev_;
    bool ready_ = false, begun_ = false;
    int lastError_ = FLOOR_OK;
    uint32_t nextTryMs_ = 0;
};
