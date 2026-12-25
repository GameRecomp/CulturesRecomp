# SPDX-License-Identifier: MIT
# For editors that debug CMake targets (VS Code with CMake Tools): the target `cultures` is the
# program as Cargo builds it, in the Debug configuration with Cargo's dev profile, else with the
# release profile. Cargo does the building; this file only makes its program a CMake target.
#
#   cmake -S . -B build/vscode -DCMAKE_BUILD_TYPE=Debug && cmake --build build/vscode
cmake_minimum_required(VERSION 3.21)
project(cultures LANGUAGES C)

find_program(CARGO cargo HINTS "$ENV{HOME}/.cargo/bin" "$ENV{USERPROFILE}/.cargo/bin" REQUIRED)

if(NOT CMAKE_BUILD_TYPE OR CMAKE_BUILD_TYPE STREQUAL "Debug")
    set(profile_args "")
    set(profile_dir debug)
else()
    set(profile_args --release)
    set(profile_dir release)
endif()
set(built "${CMAKE_SOURCE_DIR}/target/${profile_dir}/cultures${CMAKE_EXECUTABLE_SUFFIX}")

# The output is never written, so this runs on every build (Cargo knows what is out of date),
# and the stand-in below is compiled and linked anew, which puts Cargo's program in its place.
set(cargo_run "${CMAKE_BINARY_DIR}/cargo-run")
add_custom_command(
    OUTPUT "${cargo_run}"
    COMMAND "${CARGO}" build ${profile_args} -p cultures --target-dir "${CMAKE_SOURCE_DIR}/target"
    WORKING_DIRECTORY "${CMAKE_SOURCE_DIR}"
    USES_TERMINAL
    VERBATIM)
set_source_files_properties("${cargo_run}" PROPERTIES SYMBOLIC TRUE)

add_executable(cultures cmake/stand-in.c "${cargo_run}")
set_source_files_properties(cmake/stand-in.c PROPERTIES OBJECT_DEPENDS "${cargo_run}")
add_custom_command(
    TARGET cultures POST_BUILD
    COMMAND "${CMAKE_COMMAND}" -E copy "${built}" "$<TARGET_FILE:cultures>"
    VERBATIM)
