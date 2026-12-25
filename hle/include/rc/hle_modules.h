/* SPDX-License-Identifier: MIT */
/* The reimplemented DLLs (hle/rust). Registered before the executable is loaded (rc_config.setup). */
#ifndef RC_HLE_MODULES_H
#define RC_HLE_MODULES_H

#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Make every DLL's functions available. */
void rc_hle_all(void);

/* DirectDraw's display mode (0 x 0 before one is set). */
void rc_ddraw_mode(uint32_t *w, uint32_t *h);
/* Whether a DirectDraw primary surface exists (the program shows itself through DirectDraw). */
bool rc_ddraw_has_primary(void);

/* A display mode DirectDraw offers besides its own list (a game project's
 * resolution patch); 0 x 0 for none. */
void rc_ddraw_extra_mode(uint32_t w, uint32_t h);
/* Further display modes DirectDraw lists beside its own, kept (up to 8);
 * for a game that enumerates the modes once and looks its size up there. */
void rc_ddraw_add_mode(uint32_t w, uint32_t h);
/* Whether DirectDraw lists the resolution of the settings (rc_plat_game_size) among its modes (the
 * default): off for a game project whose patch offers the window's size its own way. */
void rc_ddraw_list_settings_size(bool list);
/* The next Blt from a source one column wide stretches it to `width`
 * columns; the column it takes is, within `range` columns of its own, the
 * one whose colours are closest to theirs on average (neither a shadow nor
 * a highlight). For a game project's patch that widens a picture; 0 cancels. */
void rc_ddraw_stretch_next(uint32_t width, uint32_t range);
/* The next Blt of a picture with a repeating pattern (a balustrade) draws
 * it `width` wide: its left half at the left, its right half at the right
 * end, and between them its pattern's period (found in the picture) as
 * often as fits, each copy stretched a little so that they fit exactly.
 * 0 cancels. */
void rc_ddraw_widen_next(uint32_t width);

#ifdef __cplusplus
}
#endif

#endif
