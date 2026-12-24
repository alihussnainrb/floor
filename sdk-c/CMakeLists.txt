# Floor device SDK for C.
#
# - ESP-IDF: add it with the component manager (idf_component.yml, see examples/esp-idf) or put
#   this folder in your project's components/; it builds the SDK with the mbedTLS and ESP-IDF
#   ports (esp_http_client, esp-mqtt, NVS, SNTP).
# - Any other CMake build: add_subdirectory(sdk-c) and link floor_device.
# - On its own (Linux): builds the unit tests and the example too.
#     cmake -S sdk-c -B build/sdk-c && cmake --build build/sdk-c && ctest --test-dir build/sdk-c

if(ESP_PLATFORM OR CMAKE_BUILD_EARLY_EXPANSION OR COMMAND idf_component_register)
  idf_component_register(
    SRCS "src/floor.c" "src/floor_json.c" "src/floor_util.c" "ports/mbedtls/floor_mbedtls.c"
         "ports/esp-idf/floor_esp.c"
    INCLUDE_DIRS "include" "ports/mbedtls" "ports/esp-idf"
    REQUIRES mbedtls mqtt esp_http_client nvs_flash lwip
    PRIV_REQUIRES esp-tls esp_timer)
  return()
endif()

cmake_minimum_required(VERSION 3.16)
project(floor_device VERSION 0.3.0 LANGUAGES C)

if(CMAKE_SOURCE_DIR STREQUAL PROJECT_SOURCE_DIR)
  set(FLOOR_TOP_LEVEL ON)
else()
  set(FLOOR_TOP_LEVEL OFF)
endif()

option(FLOOR_BUILD_TESTS "Build the unit tests (needs OpenSSL)" ${FLOOR_TOP_LEVEL})
option(FLOOR_BUILD_LINUX_EXAMPLE "Build the Linux example (fetches paho.mqtt.c; needs OpenSSL)" ${FLOOR_TOP_LEVEL})
option(FLOOR_PORT_OPENSSL "Build the OpenSSL key and POSIX HTTP ports" ${FLOOR_TOP_LEVEL})
option(FLOOR_PORT_MBEDTLS "Build the mbedTLS key port (needs an MbedTLS::mbedcrypto target)" OFF)

set(FLOOR_WARNINGS)
if(CMAKE_C_COMPILER_ID MATCHES "GNU|Clang")
  set(FLOOR_WARNINGS -Wall -Wextra -Wpedantic -Wshadow -Wconversion -Wno-sign-conversion)
endif()

add_library(floor_device src/floor.c src/floor_json.c src/floor_util.c)
target_include_directories(floor_device PUBLIC include)
set_target_properties(floor_device PROPERTIES C_STANDARD 99 C_STANDARD_REQUIRED ON C_EXTENSIONS OFF)
target_compile_options(floor_device PRIVATE ${FLOOR_WARNINGS})

if(FLOOR_PORT_OPENSSL OR FLOOR_BUILD_TESTS OR FLOOR_BUILD_LINUX_EXAMPLE)
  find_package(OpenSSL 3 REQUIRED)

  add_library(floor_port_openssl ports/openssl/floor_openssl.c)
  target_include_directories(floor_port_openssl PUBLIC ports/openssl)
  target_link_libraries(floor_port_openssl PUBLIC floor_device OpenSSL::Crypto)
  set_target_properties(floor_port_openssl PROPERTIES C_STANDARD 99 C_EXTENSIONS OFF)
  target_compile_options(floor_port_openssl PRIVATE ${FLOOR_WARNINGS})

  add_library(floor_port_posix ports/posix/floor_http_posix.c)
  target_include_directories(floor_port_posix PUBLIC ports/posix)
  target_link_libraries(floor_port_posix PUBLIC OpenSSL::SSL)
  set_target_properties(floor_port_posix PROPERTIES C_STANDARD 99 C_EXTENSIONS OFF)
  target_compile_options(floor_port_posix PRIVATE ${FLOOR_WARNINGS})
endif()

if(FLOOR_PORT_MBEDTLS)
  add_library(floor_port_mbedtls ports/mbedtls/floor_mbedtls.c)
  target_include_directories(floor_port_mbedtls PUBLIC ports/mbedtls)
  target_link_libraries(floor_port_mbedtls PUBLIC floor_device MbedTLS::mbedcrypto)
  set_target_properties(floor_port_mbedtls PROPERTIES C_STANDARD 99 C_EXTENSIONS OFF)
  target_compile_options(floor_port_mbedtls PRIVATE ${FLOOR_WARNINGS})
endif()

if(FLOOR_BUILD_TESTS)
  enable_testing()
  add_executable(floor_tests tests/test_floor.c)
  target_link_libraries(floor_tests PRIVATE floor_device floor_port_openssl)
  set_target_properties(floor_tests PROPERTIES C_STANDARD 99 C_EXTENSIONS OFF)
  target_compile_options(floor_tests PRIVATE ${FLOOR_WARNINGS})
  add_test(NAME floor_tests COMMAND floor_tests)

  # Against a running Floor: tests/e2e/run.sh <build>/floor_e2e (not part of ctest).
  add_executable(floor_e2e tests/e2e/e2e_floor.c)
  target_link_libraries(floor_e2e PRIVATE floor_device floor_port_openssl floor_port_posix)
  set_target_properties(floor_e2e PROPERTIES C_STANDARD 99 C_EXTENSIONS OFF)
  target_compile_options(floor_e2e PRIVATE ${FLOOR_WARNINGS})
endif()

if(FLOOR_BUILD_LINUX_EXAMPLE)
  add_subdirectory(examples/linux)
endif()
