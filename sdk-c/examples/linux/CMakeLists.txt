# The Linux example: paho.mqtt.c (Eclipse) for MQTT, the POSIX port for HTTPS, and an OpenSSL
# key file.
#
# It uses an installed paho (Debian and Ubuntu: apt install libpaho-mqtt-dev), or, with
# -DFLOOR_FETCH_PAHO=ON, downloads paho.mqtt.c 1.3.16 from GitHub and builds it with the example.
option(FLOOR_FETCH_PAHO "Download and build paho.mqtt.c for the example" OFF)

find_package(eclipse-paho-mqtt-c CONFIG QUIET)

if(TARGET eclipse-paho-mqtt-c::paho-mqtt3cs)
  set(FLOOR_PAHO eclipse-paho-mqtt-c::paho-mqtt3cs)
elseif(TARGET eclipse-paho-mqtt-c::paho-mqtt3cs-static)
  set(FLOOR_PAHO eclipse-paho-mqtt-c::paho-mqtt3cs-static)
elseif(FLOOR_FETCH_PAHO)
  include(FetchContent)
  set(PAHO_WITH_SSL ON CACHE BOOL "" FORCE)
  set(PAHO_BUILD_STATIC ON CACHE BOOL "" FORCE)
  set(PAHO_BUILD_SHARED OFF CACHE BOOL "" FORCE)
  set(PAHO_BUILD_SAMPLES OFF CACHE BOOL "" FORCE)
  set(PAHO_BUILD_DOCUMENTATION OFF CACHE BOOL "" FORCE)
  set(PAHO_ENABLE_TESTING OFF CACHE BOOL "" FORCE)
  FetchContent_Declare(
    paho_mqtt_c
    GIT_REPOSITORY https://github.com/eclipse-paho/paho.mqtt.c.git
    GIT_TAG v1.3.16
    GIT_SHALLOW TRUE)
  FetchContent_MakeAvailable(paho_mqtt_c)
  set(FLOOR_PAHO paho-mqtt3cs-static)
else()
  message(STATUS "floor: skipping the Linux example: install libpaho-mqtt-dev, or configure with -DFLOOR_FETCH_PAHO=ON")
  return()
endif()

add_executable(floor_device_example main.c)
target_link_libraries(floor_device_example PRIVATE floor_device floor_port_openssl floor_port_posix ${FLOOR_PAHO})
if(DEFINED paho_mqtt_c_SOURCE_DIR)
  target_include_directories(floor_device_example PRIVATE ${paho_mqtt_c_SOURCE_DIR}/src)
endif()
set_target_properties(floor_device_example PROPERTIES C_STANDARD 99 C_EXTENSIONS OFF)
target_compile_options(floor_device_example PRIVATE ${FLOOR_WARNINGS})
