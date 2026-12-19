# Compiles the Arduino library (src/) and the Sensor sketch's use of it against ESP-IDF 5.4:
#   sdk-arduino/tools/vendor.sh && cd sdk-arduino/tools/idf-check && idf.py set-target esp32 build
cmake_minimum_required(VERSION 3.16)
include($ENV{IDF_PATH}/tools/cmake/project.cmake)
project(arduino_lib_check)
