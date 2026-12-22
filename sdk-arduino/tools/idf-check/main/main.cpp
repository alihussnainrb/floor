// The Sensor sketch's use of the library, without Arduino's own functions.
#include <FloorDevice.h>
#include <stdio.h>
static FloorDevice device("https://app.usefloor.dev", "mqtts://app.usefloor.dev:8883", "sl");
static int intervalS = 10;
extern "C" void app_main(void) {
  device.claimCode("K4M7").kind("sl-sensor").firmwareVersion("1.0.0").outbox(8192).subscribe("app/display");
  device.onCommand([](FloorCommand &cmd) {
    bool on = false; int64_t n; char s[16];
    if (cmd.is("ping")) cmd.ack("\"pong\"");
    else if (cmd.arg("on", on) || cmd.arg("n", n) || cmd.arg("s", s, sizeof s)) cmd.ack();
    else cmd.fail("unknown command");
  });
  device.onSettings([](FloorSettings &s) {
    int64_t every; if (s.get("telemetry_interval_s", every)) intervalS = (int)every; s.reportApplied();
  });
  device.onRelease([](const floor_ota_offer_t *o) { if (o) printf("%s\n", o->release); });
  device.onMessage([](const char *sub, const uint8_t *, size_t n) { printf("%s %u\n", sub, (unsigned)n); });
  if (!device.begin()) { printf("%s\n", device.lastErrorText()); return; }
  for (;;) {
    device.loop();
    device.telemetry("{\"temp_c\":21.5}");
    if (device.connected()) device.health("{\"uptime_s\":1}");
    printf("%s %s %u\n", device.hardwareId(), device.organization(), (unsigned)device.outboxStats().queued);
    vTaskDelay(pdMS_TO_TICKS(intervalS * 1000));
  }
}
