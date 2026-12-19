# Floor device SDK for C

Floor's device protocol in C99 for any firmware: claim, the hourly device token, MQTT topics,
telemetry with an offline outbox, settings, commands, release offers and Floor Connect rings. It
allocates nothing and does no I/O itself: you give it an HTTP POST, four MQTT calls, a P-256
signer and a clock.

| Port | What it gives |
|------|---------------|
| [ports/esp-idf](ports/esp-idf) | ESP-IDF 5: esp_http_client, esp-mqtt, the key in NVS, SNTP ([example](../examples/devices/esp-idf)) |
| [ports/mbedtls](ports/mbedtls) | the device key and release signature checks on mbedTLS 3 (ESP-IDF, Zephyr, most RTOSes) |
| [ports/openssl](ports/openssl), [ports/posix](ports/posix) | Linux: the key in a file, HTTP over OpenSSL ([example](examples/linux)) |

On ESP-IDF, add it with the component manager:

```sh
idf.py add-dependency "alihussnainrb/floor_device^0.2.0"
```

or put this folder in your project's `components/`. For the Arduino core, see
[sdk-arduino](../sdk-arduino).

## The loop

```c
floor_init(&dev, &opts);
floor_outbox_init(&dev, outbox, sizeof outbox);   /* keep readings while offline */
floor_claim(&dev);                                /* once; harmless again */
for (;;) {
    if (!dev.connected && floor_connect(&dev) != FLOOR_OK) {
        sleep_ms(floor_retry_delay_ms(&dev));     /* jittered: a fleet doesn't come back at once */
        continue;
    }
    /* hand each MQTT message to floor_handle_message; on a drop call floor_connection_lost */
    floor_publish_telemetry(&dev, "{\"temp_c\":21.5}");
    floor_tick(&dev);                             /* renews the token, sends the backlog */
}
```

Readings taken offline get a `ts` and wait in the outbox (oldest dropped when full, readings
over 6 days old dropped); `floor_tick` sends them as `telemetry/batch` messages after a random
0-3 s pause. Make your transport's QoS 1 publish return once the broker acknowledged it (the
ESP-IDF port does) so a batch leaves the outbox only once Floor has it.

Build and test on Linux:

```sh
cmake -S sdk-c -B build/sdk-c && cmake --build build/sdk-c && ctest --test-dir build/sdk-c
FLOOR_OPERATOR_TOKEN=… FLOOR_PROJECT=sac sdk-c/tests/e2e/run.sh build/sdk-c/floor_e2e
```
