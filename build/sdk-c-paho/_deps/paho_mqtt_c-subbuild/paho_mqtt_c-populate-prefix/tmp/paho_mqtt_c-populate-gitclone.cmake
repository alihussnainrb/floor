# Distributed under the OSI-approved BSD 3-Clause License.  See accompanying
# file Copyright.txt or https://cmake.org/licensing for details.

cmake_minimum_required(VERSION 3.5)

if(EXISTS "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-subbuild/paho_mqtt_c-populate-prefix/src/paho_mqtt_c-populate-stamp/paho_mqtt_c-populate-gitclone-lastrun.txt" AND EXISTS "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-subbuild/paho_mqtt_c-populate-prefix/src/paho_mqtt_c-populate-stamp/paho_mqtt_c-populate-gitinfo.txt" AND
  "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-subbuild/paho_mqtt_c-populate-prefix/src/paho_mqtt_c-populate-stamp/paho_mqtt_c-populate-gitclone-lastrun.txt" IS_NEWER_THAN "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-subbuild/paho_mqtt_c-populate-prefix/src/paho_mqtt_c-populate-stamp/paho_mqtt_c-populate-gitinfo.txt")
  message(STATUS
    "Avoiding repeated git clone, stamp file is up to date: "
    "'/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-subbuild/paho_mqtt_c-populate-prefix/src/paho_mqtt_c-populate-stamp/paho_mqtt_c-populate-gitclone-lastrun.txt'"
  )
  return()
endif()

execute_process(
  COMMAND ${CMAKE_COMMAND} -E rm -rf "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-src"
  RESULT_VARIABLE error_code
)
if(error_code)
  message(FATAL_ERROR "Failed to remove directory: '/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-src'")
endif()

# try the clone 3 times in case there is an odd git clone issue
set(error_code 1)
set(number_of_tries 0)
while(error_code AND number_of_tries LESS 3)
  execute_process(
    COMMAND "/root/.claude/rm-guard/917fea9804fb9b0969680900bebc6b0a/git"
            clone --no-checkout --depth 1 --no-single-branch --config "advice.detachedHead=false" "https://github.com/eclipse-paho/paho.mqtt.c.git" "paho_mqtt_c-src"
    WORKING_DIRECTORY "/home/user/floor/build/sdk-c-paho/_deps"
    RESULT_VARIABLE error_code
  )
  math(EXPR number_of_tries "${number_of_tries} + 1")
endwhile()
if(number_of_tries GREATER 1)
  message(STATUS "Had to git clone more than once: ${number_of_tries} times.")
endif()
if(error_code)
  message(FATAL_ERROR "Failed to clone repository: 'https://github.com/eclipse-paho/paho.mqtt.c.git'")
endif()

execute_process(
  COMMAND "/root/.claude/rm-guard/917fea9804fb9b0969680900bebc6b0a/git"
          checkout "v1.3.16" --
  WORKING_DIRECTORY "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-src"
  RESULT_VARIABLE error_code
)
if(error_code)
  message(FATAL_ERROR "Failed to checkout tag: 'v1.3.16'")
endif()

set(init_submodules TRUE)
if(init_submodules)
  execute_process(
    COMMAND "/root/.claude/rm-guard/917fea9804fb9b0969680900bebc6b0a/git" 
            submodule update --recursive --init 
    WORKING_DIRECTORY "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-src"
    RESULT_VARIABLE error_code
  )
endif()
if(error_code)
  message(FATAL_ERROR "Failed to update submodules in: '/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-src'")
endif()

# Complete success, update the script-last-run stamp file:
#
execute_process(
  COMMAND ${CMAKE_COMMAND} -E copy "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-subbuild/paho_mqtt_c-populate-prefix/src/paho_mqtt_c-populate-stamp/paho_mqtt_c-populate-gitinfo.txt" "/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-subbuild/paho_mqtt_c-populate-prefix/src/paho_mqtt_c-populate-stamp/paho_mqtt_c-populate-gitclone-lastrun.txt"
  RESULT_VARIABLE error_code
)
if(error_code)
  message(FATAL_ERROR "Failed to copy script-last-run stamp file: '/home/user/floor/build/sdk-c-paho/_deps/paho_mqtt_c-subbuild/paho_mqtt_c-populate-prefix/src/paho_mqtt_c-populate-stamp/paho_mqtt_c-populate-gitclone-lastrun.txt'")
endif()
