// SPDX-License-Identifier: MIT
//! The filters with SDL's `gpu` renderer (Vulkan, Direct3D 12, Metal): a custom fragment shader
//! in place of the renderer's own while it copies a texture (`SDL_GPURenderState`).

use std::ffi::CStr;
use std::ptr::{null, null_mut};

use sdl3_sys::everything::*;

use crate::gpu::{programs, Kind, KINDS};
use crate::scale::Filter;

/// A program in the forms `build.rs` made: SPIR-V, MSL and DXIL (empty without `dxc`).
macro_rules! forms {
    ($name:literal) => {
        [
            include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".spv")).as_slice(),
            include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".msl")).as_slice(),
            include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".dxil")).as_slice(),
        ]
    };
}

fn forms(kind: Kind) -> [&'static [u8]; 3] {
    match kind {
        Kind::Smooth => forms!("smooth"),
        Kind::Bicubic => forms!("bicubic"),
        Kind::Lanczos => forms!("lanczos"),
        Kind::Xbr => forms!("xbr"),
        Kind::Easu => forms!("easu"),
        Kind::Rcas => forms!("rcas"),
        Kind::Scanlines => forms!("scanlines"),
        Kind::Crt => forms!("crt"),
    }
}

struct Texture {
    texture: *mut SDL_Texture,
    size: (i32, i32),
}

pub(crate) struct Sdl {
    renderer: *mut SDL_Renderer,
    device: *mut SDL_GPUDevice,
    states: [*mut SDL_GPURenderState; KINDS],
    /// The picture to enlarge, the first pass of two, and what the filter draws.
    source: Option<Texture>,
    between: Option<Texture>,
    into: Option<Texture>,
    broken: bool,
}

impl Sdl {
    pub unsafe fn new(renderer: *mut SDL_Renderer) -> Option<Sdl> {
        if CStr::from_ptr(SDL_GetRendererName(renderer)).to_bytes() != b"gpu" {
            return None;
        }
        let device = SDL_GetGPURendererDevice(renderer);
        if device.is_null() {
            return None;
        }
        // A form of the programs that this device takes.
        let formats = SDL_GetGPUShaderFormats(device);
        let have_dxil = !forms(Kind::Smooth)[2].is_empty();
        if formats & (SDL_GPU_SHADERFORMAT_SPIRV | SDL_GPU_SHADERFORMAT_MSL) == 0
            && !(have_dxil && formats & SDL_GPU_SHADERFORMAT_DXIL != 0)
        {
            return None;
        }
        Some(Sdl {
            renderer,
            device,
            states: [null_mut(); KINDS],
            source: None,
            between: None,
            into: None,
            broken: false,
        })
    }

    unsafe fn state(&mut self, kind: Kind) -> Option<*mut SDL_GPURenderState> {
        let at = kind as usize;
        if !self.states[at].is_null() {
            return Some(self.states[at]);
        }
        let [spirv, msl, dxil] = forms(kind);
        let formats = SDL_GetGPUShaderFormats(self.device);
        let (code, format, entry) = if formats & SDL_GPU_SHADERFORMAT_SPIRV != 0 {
            (spirv, SDL_GPU_SHADERFORMAT_SPIRV, c"main")
        } else if formats & SDL_GPU_SHADERFORMAT_MSL != 0 {
            // `main` is taken in Metal's language; the translation renames it.
            (msl, SDL_GPU_SHADERFORMAT_MSL, c"main_")
        } else {
            (dxil, SDL_GPU_SHADERFORMAT_DXIL, c"main")
        };
        let info = SDL_GPUShaderCreateInfo {
            code_size: code.len(),
            code: code.as_ptr(),
            entrypoint: entry.as_ptr(),
            format,
            stage: SDL_GPU_SHADERSTAGE_FRAGMENT,
            num_samplers: 1,
            num_uniform_buffers: 1,
            ..Default::default()
        };
        let shader = SDL_CreateGPUShader(self.device, &info);
        if !shader.is_null() {
            let info = SDL_GPURenderStateCreateInfo {
                fragment_shader: shader,
                ..Default::default()
            };
            self.states[at] = SDL_CreateGPURenderState(self.renderer, &info);
        }
        if self.states[at].is_null() {
            eprintln!(
                "upscaling: the graphics card refuses a filter: {}",
                CStr::from_ptr(SDL_GetError()).to_string_lossy()
            );
            self.broken = true;
            return None;
        }
        Some(self.states[at])
    }

    /// The texture of the size, the one given if it has it.
    unsafe fn texture(
        &self,
        old: Option<Texture>,
        size: (i32, i32),
        access: SDL_TextureAccess,
    ) -> Option<Texture> {
        if let Some(t) = old {
            if t.size == size {
                return Some(t);
            }
            SDL_DestroyTexture(t.texture);
        }
        let texture = SDL_CreateTexture(
            self.renderer,
            SDL_PIXELFORMAT_XRGB8888,
            access,
            size.0,
            size.1,
        );
        if texture.is_null() {
            return None;
        }
        SDL_SetTextureScaleMode(texture, SDL_SCALEMODE_NEAREST);
        SDL_SetTextureBlendMode(texture, SDL_BLENDMODE_NONE);
        Some(Texture { texture, size })
    }

    /// One program over the whole of `into`, reading `from`.
    unsafe fn pass(
        &mut self,
        kind: Kind,
        from: (*mut SDL_Texture, (i32, i32)),
        into: (*mut SDL_Texture, (i32, i32)),
        swap: bool,
    ) -> Option<()> {
        let state = self.state(kind)?;
        // The uniforms as `std140` lays them out: from, to, swap, and room to 16 bytes' end.
        let sizes: [f32; 8] = [
            from.1 .0 as f32,
            from.1 .1 as f32,
            into.1 .0 as f32,
            into.1 .1 as f32,
            f32::from(u8::from(swap)),
            0.0,
            0.0,
            0.0,
        ];
        let done = SDL_SetRenderTarget(self.renderer, into.0)
            && SDL_SetGPURenderStateFragmentUniforms(
                state,
                0,
                sizes.as_ptr().cast(),
                std::mem::size_of_val(&sizes) as u32,
            )
            && SDL_SetGPURenderState(self.renderer, state)
            && SDL_RenderTexture(self.renderer, from.0, null(), null());
        SDL_SetGPURenderState(self.renderer, null_mut());
        done.then_some(())
    }

    /// Enlarge `pixels` with `filter` into `self.into`; the render target is the caller's to
    /// put back.
    unsafe fn run(
        &mut self,
        filter: Filter,
        pixels: &[u32],
        w: i32,
        h: i32,
        size: (i32, i32),
        swap: bool,
    ) -> Option<*mut SDL_Texture> {
        let first = programs(filter)?;
        if self.broken || pixels.len() < (w * h) as usize {
            return None;
        }
        let old = self.source.take();
        let source = self.texture(old, (w, h), SDL_TEXTUREACCESS_STREAMING)?;
        SDL_UpdateTexture(source.texture, null(), pixels.as_ptr().cast(), w * 4);
        let source_texture = source.texture;
        self.source = Some(source);
        let old = self.into.take();
        let into = self.texture(old, size, SDL_TEXTUREACCESS_TARGET)?;
        let into_texture = into.texture;
        self.into = Some(into);
        if first != Kind::Easu {
            self.pass(first, (source_texture, (w, h)), (into_texture, size), swap)?;
            return Some(into_texture);
        }
        let old = self.between.take();
        let between = self.texture(old, size, SDL_TEXTUREACCESS_TARGET)?;
        let between_texture = between.texture;
        self.between = Some(between);
        self.pass(
            first,
            (source_texture, (w, h)),
            (between_texture, size),
            false,
        )?;
        self.pass(
            Kind::Rcas,
            (between_texture, size),
            (into_texture, size),
            swap,
        )?;
        Some(into_texture)
    }

    pub unsafe fn show(
        &mut self,
        filter: Filter,
        pixels: &[u32],
        w: i32,
        h: i32,
        size: (i32, i32),
    ) -> Option<*mut SDL_Texture> {
        let before = SDL_GetRenderTarget(self.renderer);
        let shown = self.run(filter, pixels, w, h, size, false);
        SDL_SetRenderTarget(self.renderer, before);
        shown
    }

    pub unsafe fn enlarge(
        &mut self,
        filter: Filter,
        pixels: &[u32],
        w: i32,
        h: i32,
        out: &mut [u32],
        size: (i32, i32),
    ) -> bool {
        let (dw, dh) = (size.0 as usize, size.1 as usize);
        if out.len() < dw * dh {
            return false;
        }
        let before = SDL_GetRenderTarget(self.renderer);
        let mut done = false;
        if self.run(filter, pixels, w, h, size, false).is_some() {
            // The target is still the last pass's.
            let read = SDL_RenderReadPixels(self.renderer, null());
            if !read.is_null() {
                let s = SDL_ConvertSurface(read, SDL_PIXELFORMAT_XRGB8888);
                SDL_DestroySurface(read);
                if !s.is_null() {
                    if (*s).w >= size.0 && (*s).h >= size.1 {
                        let pitch = (*s).pitch as usize;
                        for (y, row) in out.chunks_exact_mut(dw).take(dh).enumerate() {
                            let from = (*s).pixels.cast::<u8>().add(y * pitch).cast::<u32>();
                            for (x, p) in row.iter_mut().enumerate() {
                                *p = from.add(x).read() | 0xff00_0000;
                            }
                        }
                        done = true;
                    }
                    SDL_DestroySurface(s);
                }
            }
        }
        SDL_SetRenderTarget(self.renderer, before);
        done
    }
}
