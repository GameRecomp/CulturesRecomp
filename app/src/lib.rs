// SPDX-License-Identifier: MIT
//! `cultures`: the five games in one program. A library, so that Android can load it; the
//! desktop's, the iPhone's and the browser's program is `main.rs`.

mod code;
mod games;
mod library;
#[cfg(not(target_os = "emscripten"))]
mod menu;
mod patches;
mod shell;

use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
cultures - the Cultures games, recompiled

usage: cultures                        the start menu
       cultures add PATH            add a game: a GOG installer, a CD image, a zip or a folder
       cultures add PATH --into DIR prepare a game to ship with the program in DIR, with its
                                    code translated; the program there offers it for good
       cultures list                the games added
       cultures [GAME] [options] [-- GAME_ARGS...]
                                    play; GAME as `list` names it (or its first part)

options:
  --game-dir DIR   run an installed copy without adding it
  --user-dir DIR   where the game writes saves and settings (default: the platform's
                   per-user data directory)
  --exe NAME       run another program of the install (Editor.exe, GameMp.exe)
  --check          report which of the executable's imports the HLE layer lacks
  --version        print the version
  --help           show this help

CULTURES_HOME names the folder for added games and translated code, CULTURES_BUNDLE the one
with the games prepared with the program (default: the program's own). RC_TRACE=imports logs
every API call.";

fn progress(done: u64, total: u64) {
    eprint!("\r{:3} %", done * 100 / total.max(1));
}

fn main_result(args: Vec<String>) -> Result<i32, String> {
    // Here, where both ways of starting go: SDL's activity does not call `main`.
    #[cfg(target_os = "android")]
    library::unpack_package();
    let mut game: Option<String> = None;
    let mut dir = std::env::var_os("RC_GAME_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from);
    let (mut user_dir, mut exe, mut check, mut rest) = (None, None, false, String::new());
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        let mut value = |what: &str| args.next().ok_or(format!("{what} needs a value"));
        match a.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(0);
            }
            "--version" => {
                println!(
                    "cultures {} ({})",
                    env!("CARGO_PKG_VERSION"),
                    env!("RC_GIT_HASH")
                );
                return Ok(0);
            }
            "--check" => check = true,
            "--game-dir" => dir = Some(PathBuf::from(value("--game-dir")?)),
            "--user-dir" => user_dir = Some(PathBuf::from(value("--user-dir")?)),
            "--exe" => exe = Some(value("--exe")?),
            "--" => rest = args.by_ref().collect::<Vec<_>>().join(" "),
            "add" if game.is_none() => {
                let source = PathBuf::from(value("add")?);
                let into = match args.next().as_deref() {
                    Some("--into") => {
                        Some(PathBuf::from(args.next().ok_or("--into needs a folder")?))
                    }
                    Some(other) => return Err(format!("unknown argument '{other}'\n\n{USAGE}")),
                    None => None,
                };
                let base = into.clone().unwrap_or_else(library::home);
                let e = library::add(&base, &source, &mut progress)?;
                eprintln!("\radded {}", e.name);
                #[cfg(not(target_os = "emscripten"))]
                if into.is_some() {
                    shell::prepare(&e.dir, &base.join("code"))?;
                }
                return Ok(0);
            }
            "list" if game.is_none() => {
                for e in library::list() {
                    let title = games::by_id(&e.game).map_or(e.game.as_str(), |g| g.title);
                    let language = shell::install_language(&e.dir, &e.variant).unwrap_or("");
                    println!("{:<22} {title}  {language}", e.name);
                }
                return Ok(0);
            }
            _ if game.is_none() && !a.starts_with('-') => game = Some(a),
            _ => return Err(format!("unknown argument '{a}'\n\n{USAGE}")),
        }
    }
    let dir = match (dir, game) {
        (Some(d), _) => d,
        (None, Some(name)) => {
            library::find(&name, &rc_platform::ui::languages())
                .ok_or_else(|| format!("no game '{name}' added (see `cultures list`)"))?
                .dir
        }
        #[cfg(not(target_os = "emscripten"))]
        (None, None) if !check => match menu::open()? {
            Some(start) => {
                exe = start.exe.or(exe);
                start.dir
            }
            None => return Ok(0),
        },
        (None, None) => match library::list().as_slice() {
            [only] => only.dir.clone(),
            [] => return Err(format!("no game added yet\n\n{USAGE}")),
            _ => return Err("several games are added: name one (see `cultures list`)".into()),
        },
    };
    if check {
        shell::check(&dir, exe.as_deref())?;
        return Ok(0);
    }
    shell::run(shell::Run {
        dir,
        exe,
        user_dir,
        args: rest,
    })
}

/// The program, as the command line starts it.
pub fn main() -> ExitCode {
    #[cfg(target_os = "ios")]
    return ExitCode::from(rc_platform::host::run_app(app_main) as u8);
    #[cfg(not(target_os = "ios"))]
    match main_result(std::env::args().skip(1).collect()) {
        Ok(code) => ExitCode::from(code as u8),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// The start on Android: SDL's activity calls this in libmain.so (tools/build-android).
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "C" fn SDL_main(_argc: i32, _argv: *const *const std::ffi::c_char) -> i32 {
    app_main()
}

/// The program as an app: without arguments, and with its errors on the screen.
#[cfg(any(target_os = "android", target_os = "ios"))]
fn app_main() -> i32 {
    match main_result(Vec::new()) {
        Ok(code) => code,
        Err(e) => {
            rc_platform::host::message_error("Cultures", &e);
            1
        }
    }
}
