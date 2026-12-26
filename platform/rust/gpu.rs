// SPDX-License-Identifier: MIT
//! The upscaling filters on the graphics card (`shaders/`). Which way depends on SDL's
//! renderer: OpenGL and OpenGL ES run the GLSL itself (`gpu_gl.rs`); SDL's `gpu` renderer
//! (Vulkan, Direct3D 12, Metal) takes it as `build.rs` translated it (`gpu_sdl.rs`). The other
//! renderers (software above all) have no filters.

use sdl3_sys::everything::*;

use crate::gpu_gl::Gl;
#[cfg(not(target_os = "emscripten"))]
use crate::gpu_sdl::Sdl;
use crate::scale::Filter;

/// The programs, compiled when first used.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Smooth,
    Bicubic,
    Lanczos,
    Xbr,
    Easu,
    Rcas,
    Scanlines,
    Crt,
}

pub(crate) const KINDS: usize = 8;

impl Kind {
    /// The GLSL: what is defined for it, and its text.
    pub fn source(self) -> (&'static str, &'static str) {
        match self {
            Kind::Smooth => ("", include_str!("shaders/smooth.glsl")),
            Kind::Bicubic => ("", include_str!("shaders/separable.glsl")),
            Kind::Lanczos => ("#define LANCZOS\n", include_str!("shaders/separable.glsl")),
            Kind::Xbr => ("", include_str!("shaders/xbr.glsl")),
            Kind::Easu => ("", include_str!("shaders/easu.glsl")),
            Kind::Rcas => ("", include_str!("shaders/rcas.glsl")),
            Kind::Scanlines => ("", include_str!("shaders/screen.glsl")),
            Kind::Crt => ("#define MASK\n", include_str!("shaders/screen.glsl")),
        }
    }
}

/// A filter's (first) program; none for pixel exact. FSR's second is [`Kind::Rcas`].
pub(crate) fn programs(filter: Filter) -> Option<Kind> {
    Some(match filter {
        Filter::Sharp => return None,
        // On the screen the renderer does this one itself; here for the wheel zoom.
        Filter::Smooth => Kind::Smooth,
        Filter::Bicubic => Kind::Bicubic,
        Filter::Lanczos => Kind::Lanczos,
        Filter::Xbr => Kind::Xbr,
        Filter::Fsr => Kind::Easu,
        Filter::Scanlines => Kind::Scanlines,
        Filter::Crt => Kind::Crt,
    })
}

pub(crate) enum Gpu {
    Gl(Box<Gl>),
    #[cfg(not(target_os = "emscripten"))]
    Sdl(Box<Sdl>),
}

impl Gpu {
    /// For `renderer`, if it can run the filters.
    ///
    /// # Safety
    /// The renderer lives at least as long as this, on this thread.
    pub unsafe fn new(renderer: *mut SDL_Renderer) -> Option<Gpu> {
        if let Some(gl) = Gl::new(renderer) {
            return Some(Gpu::Gl(Box::new(gl)));
        }
        #[cfg(not(target_os = "emscripten"))]
        if let Some(sdl) = Sdl::new(renderer) {
            return Some(Gpu::Sdl(Box::new(sdl)));
        }
        None
    }

    /// `pixels` (0xAARRGGBB, `w` x `h`) enlarged to `size` in a texture of the renderer's.
    pub unsafe fn show(
        &mut self,
        filter: Filter,
        pixels: &[u32],
        w: i32,
        h: i32,
        size: (i32, i32),
    ) -> Option<*mut SDL_Texture> {
        match self {
            Gpu::Gl(g) => g.show(filter, pixels, w, h, size),
            #[cfg(not(target_os = "emscripten"))]
            Gpu::Sdl(g) => g.show(filter, pixels, w, h, size),
        }
    }

    /// `pixels` (`w` x `h`) enlarged to `size`, read back into `out` as 0xFFRRGGBB.
    pub unsafe fn enlarge(
        &mut self,
        filter: Filter,
        pixels: &[u32],
        w: i32,
        h: i32,
        out: &mut [u32],
        size: (i32, i32),
    ) -> bool {
        match self {
            Gpu::Gl(g) => g.enlarge(filter, pixels, w, h, out, size),
            #[cfg(not(target_os = "emscripten"))]
            Gpu::Sdl(g) => g.enlarge(filter, pixels, w, h, out, size),
        }
    }
}
