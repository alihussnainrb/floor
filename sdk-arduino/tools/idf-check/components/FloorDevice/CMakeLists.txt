# The Arduino library as an ESP-IDF component: the ESP32 Arduino core 3.x is ESP-IDF 5, so this
# compiles what an Arduino build compiles. Run tools/vendor.sh first.
set(lib "${CMAKE_CURRENT_LIST_DIR}/../../../../src")
file(GLOB_RECURSE srcs "${lib}/*.c" "${lib}/*.cpp")
idf_component_register(SRCS ${srcs} INCLUDE_DIRS "${lib}"
  REQUIRES mbedtls mqtt esp_http_client nvs_flash lwip esp_timer PRIV_REQUIRES esp-tls)
