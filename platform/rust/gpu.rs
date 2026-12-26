// SPDX-License-Identifier: MIT
//! The upscaling filters on the graphics card: GLSL programs (`shaders/`) run with the OpenGL
//! context of SDL's `opengl` or `opengles2` renderer (a browser's WebGL), drawing into a texture
//! that the renderer then shows like any other. With another renderer there are no filters.

use std::ffi::{CStr, CString};

use glow::HasContext;
use sdl3_sys::everything::*;

use crate::scale::Filter;

/// The programs, compiled when first used.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Smooth,
    Bicubic,
    Lanczos,
    Xbr,
    Easu,
    Rcas,
    Scanlines,
    Crt,
}

const KINDS: usize = 8;

impl Kind {
    fn source(self) -> (&'static str, &'static str) {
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

#[derive(Clone, Copy)]
struct Program {
    id: glow::Program,
    from: Option<glow::UniformLocation>,
    to: Option<glow::UniformLocation>,
    swap: Option<glow::UniformLocation>,
}

/// A texture of ours and the framebuffer that draws into it.
#[derive(Clone, Copy)]
struct Target {
    texture: glow::Texture,
    frame: glow::Framebuffer,
    size: (i32, i32),
}

pub(crate) struct Gpu {
    gl: glow::Context,
    es: bool,
    renderer: *mut SDL_Renderer,
    programs: [Option<Program>; KINDS],
    corners: glow::Buffer,
    /// The picture to enlarge, the first pass of two, and a picture read back.
    source: Option<(glow::Texture, (i32, i32))>,
    between: Option<Target>,
    back: Option<Target>,
    /// What the renderer shows: its texture, and our framebuffer onto it.
    shown: Option<(*mut SDL_Texture, glow::Framebuffer, (i32, i32))>,
    /// A program failed to compile: no more tries.
    broken: bool,
}

/// What of the renderer's OpenGL state a pass changes, to be put back.
struct Saved {
    program: i32,
    active: i32,
    texture: i32,
    buffer: i32,
    frame: i32,
    viewport: [i32; 4],
    blend: bool,
    scissor: bool,
    alignment: i32,
    row_length: i32,
    /// SDL's GLES2 renderer switches its attribute on once and counts on it.
    corner: bool,
}

fn name<T>(v: i32, of: fn(std::num::NonZeroU32) -> T) -> Option<T> {
    std::num::NonZeroU32::new(v as u32).map(of)
}

impl Gpu {
    /// For `renderer`, if it is one of the two OpenGL ones.
    ///
    /// # Safety
    /// The renderer lives at least as long as this, on this thread.
    pub unsafe fn new(renderer: *mut SDL_Renderer) -> Option<Gpu> {
        let kind = CStr::from_ptr(SDL_GetRendererName(renderer)).to_bytes();
        let es = match kind {
            b"opengl" => false,
            b"opengles2" => true,
            _ => return None,
        };
        SDL_FlushRenderer(renderer);
        let gl = glow::Context::from_loader_function(|f| {
            let f = CString::new(f).unwrap_or_default();
            SDL_GL_GetProcAddress(f.as_ptr()).map_or(std::ptr::null(), |p| p as *const _)
        });
        let corners = gl.create_buffer().ok()?;
        let before = gl.get_parameter_i32(glow::ARRAY_BUFFER_BINDING);
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(corners));
        // One triangle over the whole of the target.
        let points: [f32; 6] = [-1.0, -1.0, 3.0, -1.0, -1.0, 3.0];
        let bytes: Vec<u8> = points.iter().flat_map(|p| p.to_le_bytes()).collect();
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::STATIC_DRAW);
        gl.bind_buffer(glow::ARRAY_BUFFER, name(before, glow::NativeBuffer));
        Some(Gpu {
            gl,
            es,
            renderer,
            programs: [None; KINDS],
            corners,
            source: None,
            between: None,
            back: None,
            shown: None,
            broken: false,
        })
    }

    unsafe fn compile(&self, kind: Kind) -> Result<Program, String> {
        let gl = &self.gl;
        let version = if self.es {
            "#version 100\n"
        } else {
            "#version 110\n"
        };
        let (defines, body) = kind.source();
        let vertex = format!(
            "{version}attribute vec2 corner;\nvoid main() {{ gl_Position = vec4(corner, 0.0, 1.0); }}\n"
        );
        let fragment = format!(
            "{version}{defines}{}{body}",
            include_str!("shaders/common.glsl")
        );
        let id = gl.create_program()?;
        for (stage, source) in [
            (glow::VERTEX_SHADER, vertex),
            (glow::FRAGMENT_SHADER, fragment),
        ] {
            let shader = gl.create_shader(stage)?;
            gl.shader_source(shader, &source);
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                return Err(gl.get_shader_info_log(shader));
            }
            gl.attach_shader(id, shader);
            gl.delete_shader(shader);
        }
        gl.bind_attrib_location(id, 0, "corner");
        gl.link_program(id);
        if !gl.get_program_link_status(id) {
            return Err(gl.get_program_info_log(id));
        }
        Ok(Program {
            id,
            from: gl.get_uniform_location(id, "from"),
            to: gl.get_uniform_location(id, "to"),
            swap: gl.get_uniform_location(id, "swap"),
        })
    }

    unsafe fn program(&mut self, kind: Kind) -> Option<Program> {
        if let Some(p) = self.programs[kind as usize] {
            return Some(p);
        }
        if self.broken {
            return None;
        }
        match self.compile(kind) {
            Ok(p) => self.programs[kind as usize] = Some(p),
            Err(e) => {
                eprintln!("upscaling: the graphics card refuses a filter: {e}");
                self.broken = true;
            }
        }
        self.programs[kind as usize]
    }

    unsafe fn save(&self) -> Saved {
        let gl = &self.gl;
        SDL_FlushRenderer(self.renderer);
        let program = gl.get_parameter_i32(glow::CURRENT_PROGRAM);
        let active = gl.get_parameter_i32(glow::ACTIVE_TEXTURE);
        gl.active_texture(glow::TEXTURE0);
        let mut viewport = [0; 4];
        gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
        let saved = Saved {
            program,
            active,
            texture: gl.get_parameter_i32(glow::TEXTURE_BINDING_2D),
            buffer: gl.get_parameter_i32(glow::ARRAY_BUFFER_BINDING),
            frame: gl.get_parameter_i32(glow::FRAMEBUFFER_BINDING),
            viewport,
            corner: {
                let mut on = [0.0];
                gl.get_vertex_attrib_parameter_f32_slice(
                    0,
                    glow::VERTEX_ATTRIB_ARRAY_ENABLED,
                    &mut on,
                );
                on[0] != 0.0
            },
            blend: gl.is_enabled(glow::BLEND),
            scissor: gl.is_enabled(glow::SCISSOR_TEST),
            alignment: gl.get_parameter_i32(glow::UNPACK_ALIGNMENT),
            row_length: if self.es {
                0
            } else {
                gl.get_parameter_i32(glow::UNPACK_ROW_LENGTH)
            },
        };
        gl.disable(glow::BLEND);
        gl.disable(glow::SCISSOR_TEST);
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
        if !self.es {
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
        }
        saved
    }

    unsafe fn restore(&self, s: Saved) {
        let gl = &self.gl;
        if !s.corner {
            gl.disable_vertex_attrib_array(0);
        }
        gl.use_program(name(s.program, glow::NativeProgram));
        gl.bind_texture(glow::TEXTURE_2D, name(s.texture, glow::NativeTexture));
        gl.active_texture(s.active as u32);
        gl.bind_buffer(glow::ARRAY_BUFFER, name(s.buffer, glow::NativeBuffer));
        gl.bind_framebuffer(glow::FRAMEBUFFER, name(s.frame, glow::NativeFramebuffer));
        let [x, y, w, h] = s.viewport;
        gl.viewport(x, y, w, h);
        if s.blend {
            gl.enable(glow::BLEND);
        }
        if s.scissor {
            gl.enable(glow::SCISSOR_TEST);
        }
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, s.alignment);
        if !self.es {
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, s.row_length);
        }
    }

    unsafe fn texture(&self) -> Option<glow::Texture> {
        let gl = &self.gl;
        let t = gl.create_texture().ok()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(t));
        for (what, value) in [
            (glow::TEXTURE_MIN_FILTER, glow::NEAREST),
            (glow::TEXTURE_MAG_FILTER, glow::NEAREST),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, what, value as i32);
        }
        Some(t)
    }

    /// Put `pixels` (0xAARRGGBB, `w` x `h`) into the source texture.
    unsafe fn upload(&mut self, pixels: &[u32], w: i32, h: i32) -> Option<()> {
        let bytes = std::slice::from_raw_parts(pixels.as_ptr().cast::<u8>(), 4 * pixels.len());
        match self.source {
            Some((t, size)) if size == (w, h) => {
                self.gl.bind_texture(glow::TEXTURE_2D, Some(t));
                self.gl.tex_sub_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    0,
                    0,
                    w,
                    h,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(bytes)),
                );
            }
            old => {
                if let Some((t, _)) = old {
                    self.gl.delete_texture(t);
                }
                let t = self.texture()?;
                self.gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA as i32,
                    w,
                    h,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(bytes)),
                );
                self.source = Some((t, (w, h)));
            }
        }
        Some(())
    }

    /// A target of our own of the size, the one given if it has it.
    unsafe fn target(&self, old: Option<Target>, size: (i32, i32)) -> Option<Target> {
        let gl = &self.gl;
        if let Some(t) = old {
            if t.size == size {
                return Some(t);
            }
            gl.delete_framebuffer(t.frame);
            gl.delete_texture(t.texture);
        }
        let texture = self.texture()?;
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA as i32,
            size.0,
            size.1,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
        let frame = gl.create_framebuffer().ok()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(frame));
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            glow::TEXTURE_2D,
            Some(texture),
            0,
        );
        Some(Target {
            texture,
            frame,
            size,
        })
    }

    /// The renderer's texture of the size, and a framebuffer of ours drawing into it.
    unsafe fn output(&mut self, size: (i32, i32)) -> Option<(*mut SDL_Texture, glow::Framebuffer)> {
        if let Some((t, f, s)) = self.shown {
            if s == size {
                return Some((t, f));
            }
            self.gl.delete_framebuffer(f);
            SDL_DestroyTexture(t);
            self.shown = None;
        }
        // R, G, B in memory, so that what a program writes is what the renderer reads.
        let t = SDL_CreateTexture(
            self.renderer,
            SDL_PIXELFORMAT_XBGR8888,
            SDL_TEXTUREACCESS_TARGET,
            size.0,
            size.1,
        );
        if t.is_null() {
            return None;
        }
        SDL_SetTextureScaleMode(t, SDL_SCALEMODE_NEAREST);
        let props = SDL_GetTextureProperties(t);
        let (number, kind) = if self.es {
            (
                SDL_PROP_TEXTURE_OPENGLES2_TEXTURE_NUMBER,
                i64::from(glow::TEXTURE_2D),
            )
        } else {
            (
                SDL_PROP_TEXTURE_OPENGL_TEXTURE_NUMBER,
                SDL_GetNumberProperty(
                    props,
                    SDL_PROP_TEXTURE_OPENGL_TEXTURE_TARGET_NUMBER,
                    i64::from(glow::TEXTURE_2D),
                ),
            )
        };
        let id = name(
            SDL_GetNumberProperty(props, number, 0) as i32,
            glow::NativeTexture,
        )?;
        let gl = &self.gl;
        let before = gl.get_parameter_i32(glow::FRAMEBUFFER_BINDING);
        let frame = gl.create_framebuffer().ok()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(frame));
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::COLOR_ATTACHMENT0,
            kind as u32,
            Some(id),
            0,
        );
        gl.bind_framebuffer(glow::FRAMEBUFFER, name(before, glow::NativeFramebuffer));
        self.shown = Some((t, frame, size));
        Some((t, frame))
    }

    /// One program over the whole of `into`, reading `from`.
    unsafe fn pass(
        &self,
        program: Program,
        from: glow::Texture,
        source: (i32, i32),
        into: glow::Framebuffer,
        size: (i32, i32),
        swap: bool,
    ) {
        let gl = &self.gl;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(into));
        gl.viewport(0, 0, size.0, size.1);
        gl.use_program(Some(program.id));
        gl.uniform_2_f32(program.from.as_ref(), source.0 as f32, source.1 as f32);
        gl.uniform_2_f32(program.to.as_ref(), size.0 as f32, size.1 as f32);
        gl.uniform_1_f32(program.swap.as_ref(), f32::from(u8::from(swap)));
        gl.bind_texture(glow::TEXTURE_2D, Some(from));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.corners));
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 0, 0);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
    }

    /// Enlarge the uploaded picture with `filter` into `into`.
    unsafe fn run(
        &mut self,
        filter: Filter,
        into: glow::Framebuffer,
        size: (i32, i32),
        swap: bool,
    ) -> Option<()> {
        let (source, from) = self.source?;
        let kind = match filter {
            Filter::Sharp => return None,
            // On the screen the renderer does this one; here for the wheel zoom.
            Filter::Smooth => Kind::Smooth,
            Filter::Bicubic => Kind::Bicubic,
            Filter::Lanczos => Kind::Lanczos,
            Filter::Xbr => Kind::Xbr,
            Filter::Fsr => Kind::Easu,
            Filter::Scanlines => Kind::Scanlines,
            Filter::Crt => Kind::Crt,
        };
        let first = self.program(kind)?;
        if kind != Kind::Easu {
            self.pass(first, source, from, into, size, swap);
            return Some(());
        }
        let sharpen = self.program(Kind::Rcas)?;
        let between = self.target(self.between, size)?;
        self.between = Some(between);
        self.pass(first, source, from, between.frame, size, false);
        self.pass(sharpen, between.texture, size, into, size, swap);
        Some(())
    }

    /// `pixels` (`w` x `h`) enlarged to `size` in a texture of the renderer's.
    pub unsafe fn show(
        &mut self,
        filter: Filter,
        pixels: &[u32],
        w: i32,
        h: i32,
        size: (i32, i32),
    ) -> Option<*mut SDL_Texture> {
        if self.broken || pixels.len() < (w * h) as usize {
            return None;
        }
        SDL_FlushRenderer(self.renderer);
        let (texture, frame) = self.output(size)?;
        let saved = self.save();
        let done = self
            .upload(&pixels[..(w * h) as usize], w, h)
            .and_then(|()| self.run(filter, frame, size, false));
        self.restore(saved);
        done.map(|()| texture)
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
        let n = (size.0 * size.1) as usize;
        if self.broken || pixels.len() < (w * h) as usize || out.len() < n {
            return false;
        }
        let saved = self.save();
        let done = self
            .upload(&pixels[..(w * h) as usize], w, h)
            .and_then(|()| {
                let back = self.target(self.back, size)?;
                self.back = Some(back);
                // The programs write B, G, R: what is read is the game's pixel.
                self.run(filter, back.frame, size, true)?;
                self.gl
                    .bind_framebuffer(glow::FRAMEBUFFER, Some(back.frame));
                let bytes = std::slice::from_raw_parts_mut(out.as_mut_ptr().cast::<u8>(), 4 * n);
                self.gl.read_pixels(
                    0,
                    0,
                    size.0,
                    size.1,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelPackData::Slice(Some(bytes)),
                );
                Some(())
            });
        self.restore(saved);
        done.is_some()
    }
}
