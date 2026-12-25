# SPDX-License-Identifier: MIT
configure_file(src/version.h.in "${CMAKE_CURRENT_BINARY_DIR}/rc_version.h" @ONLY)

# The runtime is Rust (rust/, docs/RUST-PORT.md). What C is left of it: log.c, whose variadic
# functions the C code and the Rust share. The Rust library needs it, so it comes after it.
add_library(rc_log STATIC src/log.c)
target_include_directories(rc_log PUBLIC include)
add_library(rc_runtime INTERFACE)

# The modules already in Rust (docs/RUST-PORT.md), built by cargo.
find_program(RC_CARGO cargo HINTS "$ENV{HOME}/.cargo/bin" REQUIRED)
set(RC_RUST_TARGET "${CMAKE_BINARY_DIR}/cargo")
set(RC_RUST_TRIPLE "")
if(EMSCRIPTEN)
    set(RC_RUST_TRIPLE wasm32-unknown-emscripten)
elseif(ANDROID)
    if(ANDROID_ABI STREQUAL "arm64-v8a")
        set(RC_RUST_TRIPLE aarch64-linux-android)
    else()
        set(RC_RUST_TRIPLE x86_64-linux-android)
    endif()
endif()
set(RC_RUST_TRIPLE_ARGS "")
set(RC_RUST_OUT "${RC_RUST_TARGET}")
if(RC_RUST_TRIPLE)
    set(RC_RUST_TRIPLE_ARGS --target ${RC_RUST_TRIPLE})
    string(APPEND RC_RUST_OUT "/${RC_RUST_TRIPLE}")
endif()
set(RC_RUST_RUNTIME "${RC_RUST_OUT}/release/${CMAKE_STATIC_LIBRARY_PREFIX}rc_hle${CMAKE_STATIC_LIBRARY_SUFFIX}")
add_custom_target(rc_runtime_rust
    COMMAND ${CMAKE_COMMAND} -E env --unset=MAKEFLAGS --unset=MFLAGS
            "${RC_CARGO}" build --release --quiet -p rc-hle --target-dir "${RC_RUST_TARGET}" ${RC_RUST_TRIPLE_ARGS}
    WORKING_DIRECTORY "${PROJECT_SOURCE_DIR}"
    BYPRODUCTS "${RC_RUST_RUNTIME}"
    COMMENT "Building the Rust runtime (cargo)"
    VERBATIM)
add_dependencies(rc_runtime rc_runtime_rust)
# The Rust HLE modules call the platform and the HLE modules still in C.
target_link_libraries(rc_runtime INTERFACE "${RC_RUST_RUNTIME}" rc_hle rc_platform rc_log ${CMAKE_DL_LIBS})
if(WIN32)
    target_link_libraries(rc_runtime INTERFACE ntdll userenv ws2_32)
endif()

# This project's game shell (rc_game_main): finds the install, picks the lifted builds by
# hash, starts the platform and the HLE layer and runs the program.
add_library(rc_shell STATIC src/game.c)
target_include_directories(rc_shell PRIVATE "${CMAKE_CURRENT_BINARY_DIR}")
target_link_libraries(rc_shell PUBLIC rc_runtime rc_hle rc_platform)
if(EMSCRIPTEN)
    # The runtime's JavaScript (rc/web.h).
    target_link_options(rc_runtime INTERFACE "--js-library=${CMAKE_CURRENT_SOURCE_DIR}/web/library_rc.js")
elseif(NOT WIN32)
    # Guest threads run on POSIX threads on macOS (see src/thread.c).
    set(THREADS_PREFER_PTHREAD_FLAG ON)
    find_package(Threads REQUIRED)
    target_link_libraries(rc_runtime INTERFACE Threads::Threads)
endif()
if(NOT MSVC)
    target_link_libraries(rc_runtime INTERFACE m)
endif()

if(RC_BUILD_TESTS)
    add_executable(rc_runtime_tests tests/test_main.c tests/test_mem.c tests/test_cpu.c tests/test_x87.c tests/test_vm.c tests/test_thread.c tests/test_load.c)
    target_link_libraries(rc_runtime_tests PRIVATE rc_runtime)
    add_test(NAME runtime COMMAND rc_runtime_tests)
endif()
