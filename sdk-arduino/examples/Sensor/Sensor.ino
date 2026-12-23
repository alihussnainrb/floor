// A Floor sensor on an ESP32 (Arduino core 3.x): a reading every 10 s (kept while offline and
// sent in batches when the device is back), health every minute, settings applied, commands
// answered. Fill in your Wi-Fi, project and claim code.
#include <WiFi.h>
#include <FloorDevice.h>

const char *WIFI_SSID = "your-network";
const char *WIFI_PASSWORD = "your-password";

// Your project's address: copy it from the console.
FloorDevice device("https://sl.floor.example", "mqtts://sl.floor.example:8883", "sl");

int intervalS = 10;
uint32_t nextReading = 0, nextHealth = 0;

void setup() {
  Serial.begin(115200);
  WiFi.begin(WIFI_SSID, WIFI_PASSWORD);
  while (WiFi.status() != WL_CONNECTED) delay(250);

  device.claimCode("K4M7-77Q2-X9AB").kind("sl-sensor").firmwareVersion("1.0.0");
  device.onCommand([](FloorCommand &cmd) {
    if (cmd.is("ping")) {
      cmd.ack("\"pong\"");
    } else if (cmd.is("led")) {
      bool on = false;
      cmd.arg("on", on);
      digitalWrite(LED_BUILTIN, on ? HIGH : LOW);
      cmd.ack(on ? "{\"on\":true}" : "{\"on\":false}");
    } else {
      cmd.fail("unknown command");
    }
  });
  device.onSettings([](FloorSettings &s) {
    int64_t every;
    if (s.get("telemetry_interval_s", every) && every >= 1 && every <= 3600) intervalS = (int)every;
    char running[48];
    snprintf(running, sizeof running, "{\"telemetry_interval_s\":%d}", intervalS);
    s.report(running);
  });
  pinMode(LED_BUILTIN, OUTPUT);
  if (!device.begin()) {
    Serial.printf("Floor refused this device: %s\n", device.lastErrorText());
    return;
  }
  Serial.printf("%s, key %s\n", device.hardwareId(), device.keyFingerprint());
}

void loop() {
  device.loop();
  uint32_t now = millis();
  if ((int32_t)(now - nextReading) >= 0) {
    char r[64];
    snprintf(r, sizeof r, "{\"temp_c\":%.1f}", temperatureRead());
    device.telemetry(r);  // offline: kept in the outbox
    nextReading = now + intervalS * 1000u;
  }
  if (device.connected() && (int32_t)(now - nextHealth) >= 0) {
    char h[96];
    snprintf(h, sizeof h, "{\"rssi_dbm\":%d,\"uptime_s\":%u,\"free_heap_kb\":%u}", WiFi.RSSI(),
             (unsigned)(now / 1000), (unsigned)(ESP.getFreeHeap() / 1024));
    device.health(h);
    nextHealth = now + 60000;
  }
  delay(50);
}
