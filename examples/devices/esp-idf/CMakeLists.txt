# Floor on an ESP32: claim, token, MQTT over TLS, telemetry with an offline outbox, settings,
# commands and release offers.
#
#   idf.py set-target esp32s3
#   idf.py menuconfig          # "Floor example": Wi-Fi, project, claim code
#   idf.py build flash monitor
#
# It builds the SDK from this repository (../../../sdk-c, a component named sdk-c). Do the same in
# your own project: the SDK isn't in the ESP Component Registry yet.
cmake_minimum_required(VERSION 3.16)
set(EXTRA_COMPONENT_DIRS "${CMAKE_CURRENT_LIST_DIR}/../../../sdk-c")
include($ENV{IDF_PATH}/tools/cmake/project.cmake)
project(floor_esp_example)
