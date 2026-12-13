cmake_minimum_required(VERSION 3.20)
project(rocketfactory_cpp LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Release)
endif()

# The processor a build assumes: x86-64-v3 (AVX2, FMA) by default, `native` for the machine building it.
set(RF_CPU "x86-64-v3" CACHE STRING "the -march a native build targets")
find_package(Threads REQUIRED)

add_library(rf_options INTERFACE)
target_compile_options(rf_options INTERFACE
  -Wall -Wextra -Wno-psabi
  # ISO mode turns contraction off; a * b + c in the kernels is meant to be one FMA where the target has it.
  -ffp-contract=fast)
if(CMAKE_SYSTEM_PROCESSOR MATCHES "x86_64|AMD64")
  target_compile_options(rf_options INTERFACE -march=${RF_CPU})
endif()
target_link_libraries(rf_options INTERFACE Threads::Threads)

add_library(rocketfactory STATIC
  src/pool.cpp src/composite.cpp src/blur.cpp src/capi.cpp)
target_include_directories(rocketfactory PUBLIC include PRIVATE src)
target_compile_definitions(rocketfactory PRIVATE RF_BUILDING)
target_link_libraries(rocketfactory PUBLIC rf_options)

add_executable(rf-trial cli/main.cpp cli/inputs.cpp)
target_include_directories(rf-trial PRIVATE src)
target_link_libraries(rf-trial PRIVATE rocketfactory)
