/* SPDX-License-Identifier: MIT */
#include "ddraw/ddraw.h"
#include "dshow/dshow.h"
#include "gdi32/gdi32.h"
#include "rc/hle_modules.h"
#include "comctl32/comctl32.h"
#include "comdlg32/comdlg32.h"
#include "user32/user32.h"

void rc_hle_user32(void)
{
    rc_register_imports(rc_user32_setup, rc_user32_setup_count);
    rc_register_imports(rc_user32_windows, rc_user32_windows_count);
    rc_register_imports(rc_user32_input, rc_user32_input_count);
    rc_register_imports(rc_user32_draw, rc_user32_draw_count);
    rc_menu_init();
    rc_controls_init();
    rc_dialog_init();
    rc_comctl32_init();
    rc_comdlg32_init();
}

void rc_hle_gdi32(void)
{
    rc_register_imports(rc_gdi32_setup, rc_gdi32_setup_count);
    rc_register_imports(rc_gdi32_objects, rc_gdi32_objects_count);
    rc_register_imports(rc_gdi32_draw, rc_gdi32_draw_count);
    rc_register_imports(rc_gdi32_region, rc_gdi32_region_count);
    rc_register_imports(rc_gdi32_text, rc_gdi32_text_count);
    rc_register_imports(rc_gdi32_palette, rc_gdi32_palette_count);
}

void rc_hle_ddraw(void)
{
    rc_register_imports(rc_ddraw_defs, rc_ddraw_count);
    rc_register_imports(rc_d3d_defs, rc_d3d_count);
}

void rc_hle_dshow(void) { rc_dshow_init(); }

void rc_hle_all(void)
{
    rc_hle_dplay();
    rc_hle_dshow();
    rc_hle_wsock();
    rc_hle_advapi32();
    rc_hle_dinput();
    rc_hle_dmusic();
    rc_hle_dsound();
    rc_hle_shell32();
    rc_hle_winmm();
    rc_hle_mss32();
    rc_hle_ddraw();
    rc_hle_kernel32();
    rc_hle_user32();
    rc_hle_gdi32();
}
