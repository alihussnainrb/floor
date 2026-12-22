# CMake generated Testfile for 
# Source directory: /home/user/floor/sdk-c
# Build directory: /home/user/floor/build/sdk-c-paho
# 
# This file includes the relevant testing commands required for 
# testing this directory and lists subdirectories to be tested as well.
add_test(floor_tests "/home/user/floor/build/sdk-c-paho/floor_tests")
set_tests_properties(floor_tests PROPERTIES  _BACKTRACE_TRIPLES "/home/user/floor/sdk-c/CMakeLists.txt;74;add_test;/home/user/floor/sdk-c/CMakeLists.txt;0;")
subdirs("examples/linux")
