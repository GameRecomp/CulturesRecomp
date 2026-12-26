// SPDX-License-Identifier: MIT
//! The upscaling filters for SDL's `gpu` renderer: the GLSL of `rust/shaders/` as SPIR-V
//! (Vulkan), MSL (Metal) and, where Microsoft's `dxc` compiler is at hand (`DXC`, or a Windows
//! SDK's), DXIL (Direct3D 12). The OpenGL renderers compile the same files themselves.

use std::path::{Path, PathBuf};
use std::process::Command;

use naga::back::{hlsl, msl, spv};
use naga::valid::{Capabilities, ValidationFlags, Validator};

/// What `rust/shaders/common.glsl` expects, as GLSL for Vulkan says it.
const HEADER: &str = "#version 450
layout(set = 2, binding = 0) uniform texture2D source_texture;
layout(set = 2, binding = 0) uniform sampler source_sampler;
layout(set = 3, binding = 0) uniform Sizes { vec2 from; vec2 to; float swap; };
layout(location = 0) out vec4 frag_color;
#define gl_FragColor frag_color
#define SAMPLE(p) texture(sampler2D(source_texture, source_sampler), p)
// The renderer's textures come out as R, G, B.
#define ORDER rgb
";

/// The programs: name, what is defined for it, its file.
const PROGRAMS: [(&str, &str, &str); 8] = [
    ("smooth", "", "smooth"),
    ("bicubic", "", "separable"),
    ("lanczos", "#define LANCZOS\n", "separable"),
    ("xbr", "", "xbr"),
    ("easu", "", "easu"),
    ("rcas", "", "rcas"),
    ("scanlines", "", "screen"),
    ("crt", "#define MASK\n", "screen"),
];

fn dxc() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("DXC") {
        return Some(p.into());
    }
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut versions: Vec<_> = std::fs::read_dir(kits)
        .ok()?
        .flatten()
        .map(|e| e.path().join(r"x64\dxc.exe"))
        .filter(|p| p.is_file())
        .collect();
    versions.sort();
    versions.pop()
}

fn main() {
    println!("cargo:rerun-if-changed=rust/shaders");
    println!("cargo:rerun-if-env-changed=DXC");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo's OUT_DIR"));
    let source = |file: &str| {
        std::fs::read_to_string(format!("rust/shaders/{file}.glsl")).expect("a filter's source")
    };
    let common = source("common");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    let compiler = dxc().filter(|_| windows);
    for (name, defines, file) in PROGRAMS {
        let text = format!("{HEADER}{defines}{common}{}", source(file));
        let module = naga::front::glsl::Frontend::default()
            .parse(
                &naga::front::glsl::Options::from(naga::ShaderStage::Fragment),
                &text,
            )
            .unwrap_or_else(|e| panic!("{name}: {:?}", e.errors));
        // The texture and its sampler share a binding, as a combined one in Vulkan.
        let info = Validator::new(
            ValidationFlags::all() - ValidationFlags::BINDINGS,
            Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let write = |kind: &str, data: &[u8]| {
            std::fs::write(out.join(format!("{name}.{kind}")), data).expect("a shader written");
        };
        let words = spv::write_vec(&module, &info, &spv::Options::default(), None)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        write("spv", &bytes);

        // Where SDL puts a fragment shader's texture, sampler and uniforms in Metal.
        let mut resources = msl::EntryPointResources::default();
        for (_, variable) in module.global_variables.iter() {
            let Some(binding) = variable.binding.clone() else {
                continue;
            };
            let target = resources.resources.entry(binding.clone()).or_default();
            if binding.group == 2 {
                target.texture = Some(0);
                target.sampler = Some(msl::BindSamplerTarget::Resource(0));
            } else {
                target.buffer = Some(0);
            }
        }
        let options = msl::Options {
            lang_version: (2, 0),
            per_entry_point_map: [("main".to_string(), resources)].into_iter().collect(),
            fake_missing_bindings: false,
            ..msl::Options::default()
        };
        let (metal, _) = msl::write_string(&module, &info, &options, &Default::default())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        write("msl", metal.as_bytes());

        let mut dxil = Vec::new();
        if let Some(compiler) = &compiler {
            let mut text = String::new();
            let options = hlsl::Options {
                shader_model: hlsl::ShaderModel::V6_0,
                fake_missing_bindings: true,
                ..hlsl::Options::default()
            };
            hlsl::Writer::new(&mut text, &options)
                .write(&module, &info, None)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            let (input, output) = (out.join(format!("{name}.hlsl")), out.join("dxc.out"));
            std::fs::write(&input, text).expect("a shader written");
            let done = Command::new(compiler)
                .args(["-T", "ps_6_0", "-E", "main", "-Fo"])
                .arg(&output)
                .arg(&input)
                .status()
                .is_ok_and(|s| s.success());
            if done {
                dxil = std::fs::read(&output).expect("what dxc wrote");
            } else {
                println!("cargo:warning=dxc could not compile the {name} filter");
            }
        }
        write("dxil", &dxil);
    }
}
