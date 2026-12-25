# SPDX-License-Identifier: MIT
# The HLE layer is Rust (rust/), built with the runtime (runtime/CMakeLists.txt); here its C headers.
add_library(rc_hle INTERFACE)
target_include_directories(rc_hle INTERFACE include)
