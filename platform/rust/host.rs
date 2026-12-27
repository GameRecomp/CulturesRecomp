// SPDX-License-Identifier: MIT
//! The host's folders and message boxes, and what a browser is asked.

use crate::video::error;
use sdl3_sys::everything::*;
use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};

fn path(p: *const std::ffi::c_char) -> Option<PathBuf> {
    // SAFETY: a string of SDL's, or null.
    (!p.is_null())
        .then(|| PathBuf::from(unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()))
}

/// When the program ends, start it again without arguments: at the start screen. In a browser,
/// load the page again (now).
pub fn restart_at_exit() {
    #[cfg(target_os = "emscripten")]
    web::reload();
    // (A phone's program cannot start itself again; the menu does not offer it there.)
    #[cfg(not(any(target_os = "emscripten", target_os = "android", target_os = "ios")))]
    {
        extern "C" fn again() {
            // An AppImage is started through its file, whose mount ends with this program.
            let program = std::env::var_os("APPIMAGE")
                .map(PathBuf::from)
                .or_else(|| std::env::current_exe().ok());
            if let Some(program) = program {
                if let Err(e) = std::process::Command::new(&program).spawn() {
                    eprintln!("{}: {e}", program.display());
                }
            }
        }
        extern "C" {
            fn atexit(f: extern "C" fn()) -> std::ffi::c_int;
        }
        static ONCE: std::sync::Once = std::sync::Once::new();
        // SAFETY: a function of ours that stays.
        ONCE.call_once(|| unsafe {
            atexit(again);
        });
    }
}

/// The directory the program's executable is in.
pub fn base_dir() -> Option<PathBuf> {
    // SAFETY: no requirements.
    path(unsafe { SDL_GetBasePath() })
}

/// A per-user directory for what a program writes (created if needed). On iOS the app's
/// documents, which the Files app shows.
#[cfg(target_os = "ios")]
pub fn user_dir(_org: &str, app: &str) -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("HOME")?)
        .join("Documents")
        .join(app);
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

/// A per-user directory for what a program writes (created if needed).
#[cfg(not(target_os = "ios"))]
pub fn user_dir(org: &str, app: &str) -> Option<PathBuf> {
    let (org, app) = (CString::new(org).ok()?, CString::new(app).ok()?);
    // SAFETY: two strings; the result is ours to free.
    unsafe {
        let p = SDL_GetPrefPath(org.as_ptr(), app.as_ptr());
        let out = path(p);
        SDL_free(p.cast());
        out
    }
}

/// A file the program can open for what a file dialog gave. Android's gives a `content://`
/// address, which only SDL reads: its bytes are copied to `copy`.
pub fn local_file(chosen: &Path, copy: &Path) -> Result<PathBuf, String> {
    let Some(address) = chosen.to_str().filter(|s| s.starts_with("content://")) else {
        return Ok(chosen.to_path_buf());
    };
    let failed = |what: &dyn std::fmt::Display| format!("cannot read the chosen file: {what}");
    let address = CString::new(address).map_err(|e| failed(&e))?;
    let mut to = std::fs::File::create(copy).map_err(|e| failed(&e))?;
    let mut block = vec![0u8; 1 << 20];
    // SAFETY: a stream SDL opens, read into the block and closed here.
    unsafe {
        let from = SDL_IOFromFile(address.as_ptr(), c"rb".as_ptr());
        if from.is_null() {
            return Err(failed(&crate::video::error()));
        }
        loop {
            let n = SDL_ReadIO(from, block.as_mut_ptr().cast(), block.len());
            if n == 0 {
                break;
            }
            if let Err(e) = std::io::Write::write_all(&mut to, &block[..n]) {
                SDL_CloseIO(from);
                return Err(failed(&e));
            }
        }
        let status = SDL_GetIOStatus(from);
        SDL_CloseIO(from);
        if status != SDL_IO_STATUS_EOF {
            return Err(failed(&crate::video::error()));
        }
    }
    Ok(copy.to_path_buf())
}

/// Show an error to the user in a message box.
pub fn message_error(title: &str, message: &str) {
    let (Ok(title), Ok(message)) = (CString::new(title), CString::new(message)) else {
        return;
    };
    // SAFETY: two strings.
    let ok = unsafe {
        SDL_ShowSimpleMessageBox(
            SDL_MESSAGEBOX_ERROR,
            title.as_ptr(),
            message.as_ptr(),
            std::ptr::null_mut(),
        )
    };
    if !ok {
        eprintln!("{}", error());
    }
}

static CHOSEN: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

unsafe extern "C" fn chosen(
    _: *mut std::ffi::c_void,
    files: *const *const std::ffi::c_char,
    _filter: i32,
) {
    if let Some(first) = files.as_ref().and_then(|f| path(*f)) {
        CHOSEN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(first);
    }
}

/// Ask for a file, or a folder; [`dialog_result`] gives the choice when it is made.
pub fn open_dialog(folder: bool) {
    let window = crate::video::video().window;
    // SAFETY: the callback keeps no pointer of the dialog's.
    unsafe {
        if folder {
            SDL_ShowOpenFolderDialog(
                Some(chosen),
                std::ptr::null_mut(),
                window,
                std::ptr::null(),
                false,
            );
        } else {
            SDL_ShowOpenFileDialog(
                Some(chosen),
                std::ptr::null_mut(),
                window,
                std::ptr::null(),
                0,
                std::ptr::null(),
                false,
            );
        }
    }
}

pub fn dialog_result() -> Option<PathBuf> {
    CHOSEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .pop()
}

/// What the page is asked (in a browser).
#[cfg(target_os = "emscripten")]
pub mod web {
    use std::ffi::{c_char, c_int, CStr};

    extern "C" {
        fn emscripten_run_script(script: *const c_char);
        fn emscripten_run_script_int(script: *const c_char) -> c_int;
    }

    fn ask(script: &CStr) -> i32 {
        // SAFETY: a script that gives an integer.
        unsafe { emscripten_run_script_int(script.as_ptr()) }
    }

    pub fn is_fullscreen() -> bool {
        ask(c"document.fullscreenElement ? 1 : 0") != 0
    }

    /// Full screen is the page's: granted while the click that led to it is recent.
    pub fn fullscreen(on: bool) {
        let script = if on {
            c"if (!document.fullscreenElement) document.documentElement.requestFullscreen().catch(() => {})"
        } else {
            c"if (document.fullscreenElement) document.exitFullscreen().catch(() => {})"
        };
        // SAFETY: a script.
        unsafe { emscripten_run_script(script.as_ptr()) };
    }

    pub fn page_size() -> (i32, i32) {
        (
            ask(c"Math.floor(window.innerWidth * (window.devicePixelRatio || 1))"),
            ask(c"Math.floor(window.innerHeight * (window.devicePixelRatio || 1))"),
        )
    }

    pub fn reload() {
        // SAFETY: a script.
        unsafe { emscripten_run_script(c"location.reload()".as_ptr()) };
    }

    /// Hand a file of the program's to the browser as a download.
    pub fn download(path: &std::path::Path) {
        let (Some(at), Some(name)) = (path.to_str(), path.file_name().and_then(|n| n.to_str()))
        else {
            return;
        };
        if at.contains(['\'', '\\']) {
            return;
        }
        let script = format!("(function() {{ var a = document.createElement('a'); a.href = URL.createObjectURL(new Blob([FS.readFile('{at}')], {{ type: 'image/png' }})); a.download = '{name}'; a.click(); URL.revokeObjectURL(a.href); }})()");
        if let Ok(script) = std::ffi::CString::new(script) {
            // SAFETY: a script.
            unsafe { emscripten_run_script(script.as_ptr()) };
        }
    }

    /// CSS pixels per canvas pixel.
    pub fn canvas_css_scale() -> f32 {
        let thousandths = ask(c"Module.canvas && Module.canvas.width ? Math.round(1000 * Module.canvas.getBoundingClientRect().width / Module.canvas.width) : 1000");
        thousandths as f32 / 1000.0
    }
}

/// Run `main` as iOS wants a program run: the system's own loop starts first and calls it.
#[cfg(target_os = "ios")]
pub fn run_app(main: fn() -> i32) -> i32 {
    use std::ffi::{c_char, c_int};
    static MAIN: std::sync::OnceLock<fn() -> i32> = std::sync::OnceLock::new();
    unsafe extern "C" fn started(_: c_int, _: *mut *mut c_char) -> c_int {
        let code = MAIN.get().map_or(1, |main| main());
        // SDL would stay in the system's loop, with an empty screen.
        std::process::exit(code)
    }
    let _ = MAIN.set(main);
    // SAFETY: a function of SDL's kind, and no arguments.
    unsafe {
        sdl3_sys::main::SDL_RunApp(0, std::ptr::null_mut(), Some(started), std::ptr::null_mut())
    }
}

/// The app in the background. iOS ends a program that draws there, so it waits until it is back.
#[cfg(target_os = "ios")]
pub(crate) mod background {
    use sdl3_sys::everything::*;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

    static AWAY: AtomicBool = AtomicBool::new(false);

    /// SDL tells a watch at once, while it asks the system for events.
    unsafe extern "C" fn told(_: *mut std::ffi::c_void, event: *mut SDL_Event) -> bool {
        match SDL_EventType((*event).r#type) {
            SDL_EVENT_WILL_ENTER_BACKGROUND => AWAY.store(true, Relaxed),
            SDL_EVENT_DID_ENTER_FOREGROUND => AWAY.store(false, Relaxed),
            _ => {}
        }
        true
    }

    pub fn watch() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        // SAFETY: a function of ours that stays.
        ONCE.call_once(|| unsafe {
            SDL_AddEventWatch(Some(told), std::ptr::null_mut());
        });
    }

    /// After an event was taken, before anything is drawn.
    pub fn wait() {
        while AWAY.load(Relaxed) {
            // SAFETY: SDL runs; the events stay in its queue.
            unsafe {
                SDL_PumpEvents();
                SDL_Delay(20);
            }
        }
    }
}

/// Copy the asset `name` of an Android package to `to`.
#[cfg(target_os = "android")]
pub fn copy_asset(name: &str, to: &std::path::Path) -> std::io::Result<()> {
    use sdl3_sys::everything::*;
    let fail = || std::io::Error::other(format!("{name}: not in the package"));
    let name_c = std::ffi::CString::new(name).map_err(|_| fail())?;
    // SAFETY: an asset read through SDL, closed here; the buffer is ours.
    unsafe {
        let io = SDL_IOFromFile(name_c.as_ptr(), c"rb".as_ptr());
        if io.is_null() {
            return Err(fail());
        }
        let mut out = std::fs::File::create(to)?;
        let mut buffer = vec![0u8; 1 << 20];
        loop {
            let n = SDL_ReadIO(io, buffer.as_mut_ptr().cast(), buffer.len());
            if n == 0 {
                break;
            }
            std::io::Write::write_all(&mut out, &buffer[..n])?;
        }
        let complete = SDL_GetIOStatus(io) == SDL_IO_STATUS_EOF;
        SDL_CloseIO(io);
        if complete {
            Ok(())
        } else {
            Err(fail())
        }
    }
}
