# Floor on an ESP32: claim, token, MQTT over TLS, telemetry with an offline outbox, settings,
# commands and release offers.
#
#   idf.py set-target esp32s3
#   idf.py menuconfig          # "Floor example": Wi-Fi, project, claim code
#   idf.py build flash monitor
#
# It builds the SDK from this repository (../../../sdk-c, a component named sdk-c). The
# release's floor-esp-idf-example zip is this project with the SDK in components/floor_device.
cmake_minimum_required(VERSION 3.16)
set(EXTRA_COMPONENT_DIRS "${CMAKE_CURRENT_LIST_DIR}/../../../sdk-c")
include($ENV{IDF_PATH}/tools/cmake/project.cmake)
project(floor_esp_example)
