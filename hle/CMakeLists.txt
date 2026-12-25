# SPDX-License-Identifier: MIT
add_library(rc_hle STATIC
    modules.c
    user32/user32.c
    user32/window.c
    user32/input.c
    user32/uidraw.c
    user32/menu.c
    user32/controls.c
    user32/dialog.c
    comctl32/comctl32.c
    comdlg32/comdlg32.c
    gdi32/gdi32.c
    gdi32/dc.c
    gdi32/text.c
    gdi32/objects.c
    gdi32/draw.c
    gdi32/region.c
    gdi32/palette.c
)
target_include_directories(rc_hle PUBLIC include PRIVATE .)
target_link_libraries(rc_hle PUBLIC rc_runtime rc_platform)
