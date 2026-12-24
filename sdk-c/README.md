# Floor device SDK for C

Floor's device protocol in C99 for any firmware: claim, the hourly device token, MQTT topics,
telemetry with an offline outbox, settings, commands, release offers and Floor Connect rings. It
allocates nothing and does no I/O itself: you give it an HTTP POST, four MQTT calls (six to send
telemetry without waiting for each acknowledgment), a P-256 signer and a clock.

| Port | What it gives |
|------|---------------|
| [ports/esp-idf](ports/esp-idf) | ESP-IDF 5: esp_http_client, esp-mqtt, the key in NVS, SNTP ([example](https://github.com/alihussnainrb/floor/tree/main/examples/devices/esp-idf)) |
| [ports/mbedtls](ports/mbedtls) | the device key and release signature checks on mbedTLS 3 (ESP-IDF, Zephyr, most RTOSes) |
| [ports/openssl](ports/openssl), [ports/posix](ports/posix) | Linux: the key in a file, HTTP over OpenSSL ([example](examples/linux)) |

Get `floor-device-c-<version>.zip` from [the releases](https://github.com/alihussnainrb/floor/releases). On ESP-IDF, unzip it into
your project's `components/` and add `floor_device` to your main component's `PRIV_REQUIRES`; or
start from `floor-esp-idf-example-<version>.zip`, a whole project. With any other CMake build,
`add_subdirectory(floor_device)` and link `floor_device`. For the Arduino core, see
[sdk-arduino](https://github.com/alihussnainrb/floor/tree/main/sdk-arduino).

## The loop

```c
floor_init(&dev, &opts);
floor_outbox_init(&dev, outbox, sizeof outbox);   /* keep readings until Floor has them */
for (;;) {
    if (!dev.connected && ms() >= next_try) {
        if ((dev.status == FLOOR_UNCLAIMED && floor_claim(&dev) != FLOOR_OK) ||
            floor_connect(&dev) != FLOOR_OK)
            next_try = ms() + floor_retry_delay_ms(&dev);   /* jittered, 1 to 60 s */
    }
    if (time_for_a_reading())                     /* online or not */
        floor_publish_telemetry(&dev, "{\"temp_c\":21.5}");
    /* Hand each MQTT message to floor_handle_message. When the connection drops call
     * floor_connection_lost, and set next_try as above. */
    floor_tick(&dev);                             /* sends what waits, renews the token */
}
```

- **Outbox.** Every reading gets a `ts` and waits in the outbox until Floor has it, online too.
  Several go as one `telemetry/batch`, one message at a time, after a random 0-3 s pause when
  there's a backlog. Full, the oldest reading goes first; readings over 6 days old are dropped.
- **Acknowledgments.** floord acknowledges once it has stored the readings. Give the transport
  `mqtt_send` and `mqtt_acked` (the ESP-IDF port and the Linux example do), or make
  `mqtt_publish` at QoS 1 return only once the acknowledgment came.
- **Resets and deep sleep.** Put the outbox in memory that survives them (`RTC_DATA_ATTR`,
  `RTC_NOINIT_ATTR`, a mapped file on Linux): `floor_outbox_init` keeps what's whole.
- **Clock.** Give `now_ms` and `uptime_ms` as well as `now`. Readings taken before the clock is
  set then get their right time once it is.

Build and test on Linux:

```sh
cmake -S sdk-c -B build/sdk-c && cmake --build build/sdk-c && ctest --test-dir build/sdk-c
FLOOR_OPERATOR_TOKEN=… FLOOR_PROJECT=sac sdk-c/tests/e2e/run.sh build/sdk-c/floor_e2e
```
