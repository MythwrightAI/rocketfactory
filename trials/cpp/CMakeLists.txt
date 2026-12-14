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
if(EMSCRIPTEN)
  # wasm32 with SIMD and shared-memory threads: the pool's std::threads are Emscripten pthreads.
  target_compile_options(rf_options INTERFACE -msimd128 -pthread)
  target_link_options(rf_options INTERFACE -msimd128 -pthread)
elseif(CMAKE_SYSTEM_PROCESSOR MATCHES "x86_64|AMD64")
  target_compile_options(rf_options INTERFACE -march=${RF_CPU})
endif()
target_link_libraries(rf_options INTERFACE Threads::Threads)

# RF_SANITIZE=address,undefined or thread: a build checked by the compiler's sanitizers, with frame pointers kept.
set(RF_SANITIZE "" CACHE STRING "sanitizers to build with (-fsanitize=...)")
if(RF_SANITIZE)
  target_compile_options(rf_options INTERFACE -fsanitize=${RF_SANITIZE} -fno-omit-frame-pointer -fno-sanitize-recover=all)
  target_link_options(rf_options INTERFACE -fsanitize=${RF_SANITIZE})
endif()

add_library(rocketfactory STATIC
  src/pool.cpp src/composite.cpp src/blur.cpp src/colour.cpp src/path.cpp src/capi.cpp src/twins.cpp)
target_include_directories(rocketfactory PUBLIC include PRIVATE src)
target_compile_definitions(rocketfactory PRIVATE RF_BUILDING)
target_link_libraries(rocketfactory PUBLIC rf_options)

add_executable(rf-trial cli/main.cpp cli/inputs.cpp)
target_include_directories(rf-trial PRIVATE src)
target_link_libraries(rf-trial PRIVATE rocketfactory)

if(EMSCRIPTEN)
  # Node runs the program on a pthread of its own (so the pool may block it) with the real file system; workers
  # are made before main, so no thread is started while the clock runs. wasm32's 4 GB is the ceiling.
  target_link_options(rf-trial PRIVATE
    -sPROXY_TO_PTHREAD -sPTHREAD_POOL_SIZE=16 -sEXIT_RUNTIME -sNODERAWFS -sENVIRONMENT=node
    -sALLOW_MEMORY_GROWTH -sINITIAL_MEMORY=256MB -sMAXIMUM_MEMORY=4GB -sSTACK_SIZE=1MB)
endif()
