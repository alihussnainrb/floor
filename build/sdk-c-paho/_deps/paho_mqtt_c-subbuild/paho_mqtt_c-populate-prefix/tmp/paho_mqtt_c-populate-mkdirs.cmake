# Distributed under the OSI-approved BSD 3-Clause License.  See accompanying
# file Copyright.txt or https://cmake.org/licensing for details.

cmake_minimum_required(VERSION 3.5)

file(MAKE_DIRECTORY
  "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-src"
  "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-build"
  "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-subbuild/paho_mqtt_c-populate-prefix"
  "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-subbuild/paho_mqtt_c-populate-prefix/tmp"
  "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-subbuild/paho_mqtt_c-populate-prefix/src/paho_mqtt_c-populate-stamp"
  "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-subbuild/paho_mqtt_c-populate-prefix/src"
  "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-subbuild/paho_mqtt_c-populate-prefix/src/paho_mqtt_c-populate-stamp"
)

set(configSubDirs )
foreach(subDir IN LISTS configSubDirs)
    file(MAKE_DIRECTORY "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-subbuild/paho_mqtt_c-populate-prefix/src/paho_mqtt_c-populate-stamp/${subDir}")
endforeach()
if(cfgdir)
  file(MAKE_DIRECTORY "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-subbuild/paho_mqtt_c-populate-prefix/src/paho_mqtt_c-populate-stamp${cfgdir}") # cfgdir has leading slash
endif()
