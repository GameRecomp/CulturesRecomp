// SPDX-License-Identifier: MIT
//! COMDLG32: the open and save dialogs, and `GetFileTitleA`. The dialog is our own (a #32770
//! window with user32's controls): a file name, the files of the folder that match the chosen
//! type, the folders, and the types from the program's filter. It browses the program's
//! installation folder, as the program sees it (the user directory over the game's), and
//! returns guest paths. Hooks and custom templates are not run: the dialog does what the
//! program asks of it by its flags.

use crate::api::*;
use crate::kernel32::file;
use crate::user32::window;
use crate::user32::*;
use rc_runtime::{hostfs, imports};

const LB_ADDSTRING: u32 = 0x180;
const LB_RESETCONTENT: u32 = 0x184;
const LB_GETCURSEL: u32 = 0x188;
const LB_GETTEXT: u32 = 0x189;
const CB_ADDSTRING: u32 = 0x143;
const CB_GETCURSEL: u32 = 0x147;
const CB_SETCURSEL: u32 = 0x14e;
const LBN_SELCHANGE: u32 = 1;
const LBN_DBLCLK: u32 = 2;
const CBN_SELCHANGE: u32 = 1;

const OFN_OVERWRITEPROMPT: u32 = 0x2;
const OFN_PATHMUSTEXIST: u32 = 0x800;
const OFN_FILEMUSTEXIST: u32 = 0x1000;
const OFN_CREATEPROMPT: u32 = 0x2000;

// control ids, Windows' own (dlgs.h)
const ID_PATH: u32 = 0x440; // stc1
const ID_FILES: u32 = 0x460; // lst1
const ID_DIRS: u32 = 0x461; // lst2
const ID_TYPES: u32 = 0x470; // cmb1
const ID_NAME: u32 = 0x480; // edt1

const NAMES: usize = 2048;
const FILTERS: usize = 16;

/// The dialog that is open (they are modal, so there is one).
#[derive(Default)]
struct FileDialog {
    save: bool,
    ofn: u32,
    hwnd: u32,
    flags: u32,
    /// The folder shown, '/'-separated, below the installation folder.
    folder: Vec<u8>,
    /// Typed into the name field, over the chosen type's.
    pattern: Vec<u8>,
    /// The types' patterns, ';'-separated.
    filters: Vec<Vec<u8>>,
}

struct State {
    dialog: FileDialog,
    /// The folder of the last dialog, for the next.
    last_folder: Vec<u8>,
    /// A guest buffer for the controls' strings.
    scratch: u32,
    /// `CommDlgExtendedError`
    error: u32,
}

static STATE: Global<Option<State>> = Global::new(None);

fn state() -> &'static mut State {
    STATE.get().get_or_insert_with(|| State {
        dialog: FileDialog::default(),
        last_folder: Vec::new(),
        scratch: 0,
        error: 0,
    })
}

fn guest_text(s: &[u8]) -> u32 {
    let st = state();
    if st.scratch == 0 {
        st.scratch = vm::heap_alloc(0, 1024, true);
    }
    put_str(st.scratch, 1024, s);
    st.scratch
}

fn item(id: u32) -> u32 {
    dialog::item_by_id(state().dialog.hwnd, id)
}

unsafe fn send(c: *mut Cpu, id: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    window::send(c, item(id), msg, wp, lp)
}

unsafe fn send_text(c: *mut Cpu, id: u32, msg: u32, s: &[u8]) {
    let g = guest_text(s);
    send(c, id, msg, 0, g);
}

unsafe fn get_text(c: *mut Cpu, id: u32, msg: u32, wp: u32) -> Vec<u8> {
    let g = guest_text(b"");
    send(c, id, msg, if msg == WM_GETTEXT { 1024 } else { wp }, g);
    cstr(g).unwrap_or_default().to_vec()
}

/// `*` and `?`, without case.
fn matches(pattern: &[u8], name: &[u8]) -> bool {
    match pattern.first() {
        None => name.is_empty(),
        Some(b'*') => (0..=name.len()).any(|i| matches(&pattern[1..], &name[i..])),
        Some(&p) => name.first().is_some_and(|c| {
            (p == b'?' || p.eq_ignore_ascii_case(c)) && matches(&pattern[1..], &name[1..])
        }),
    }
}

/// One of the ';'-separated patterns ("*.*" matches names without a dot as well).
fn matches_any(patterns: &[u8], name: &[u8]) -> bool {
    patterns.split(|&c| c == b';').any(|p| {
        let p = p.trim_ascii_start();
        !p.is_empty() && (p == b"*.*" || matches(p, name))
    })
}

/// The names in a folder of the user directory and the game's, sorted: (name, is a folder).
fn list_folder(folder: &[u8]) -> Vec<(Vec<u8>, bool)> {
    let mut names: Vec<(Vec<u8>, bool)> = Vec::new();
    for root in [user_dir(), game_dir()].into_iter().flatten() {
        let listing =
            hostfs::resolve(root, folder, false).and_then(|p| hostfs::list(&hostfs::path(&p)));
        for (name, is_dir, _) in listing.into_iter().flatten() {
            let name = name.into_encoded_bytes();
            let known = names.iter().any(|n| n.0.eq_ignore_ascii_case(&name));
            if name != b"." && name != b".." && !known && names.len() < NAMES {
                names.push((name, is_dir));
            }
        }
    }
    names.sort_by_cached_key(|n| n.0.to_ascii_lowercase());
    names
}

/// The guest path of a folder or file below the installation folder.
fn guest_path(relative: &[u8]) -> Vec<u8> {
    let mut out = guest_dir().unwrap_or_default().to_vec();
    if !relative.is_empty() {
        out.push(b'\\');
        out.extend_from_slice(relative);
    }
    for c in &mut out {
        if *c == b'/' {
            *c = b'\\';
        }
    }
    out
}

fn join(folder: &[u8], name: &[u8]) -> Vec<u8> {
    let mut out = folder.to_vec();
    if !out.is_empty() {
        out.push(b'/');
    }
    out.extend_from_slice(name);
    out
}

/// ".." and "." taken out of a '/'-separated path below the installation folder.
fn normalise(path: &[u8]) -> Vec<u8> {
    let mut parts: Vec<&[u8]> = Vec::new();
    for p in path.split(|&c| c == b'/') {
        match p {
            b"" | b"." => {}
            b".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join(&b'/')
}

unsafe fn refresh(c: *mut Cpu) {
    let folder = state().dialog.folder.clone();
    let names = list_folder(&folder);
    let chosen = send(c, ID_TYPES, CB_GETCURSEL, 0, 0) as usize;
    let d = &state().dialog;
    let pattern = if d.pattern.is_empty() {
        d.filters
            .get(chosen)
            .cloned()
            .unwrap_or_else(|| b"*.*".to_vec())
    } else {
        d.pattern.clone()
    };
    send(c, ID_FILES, LB_RESETCONTENT, 0, 0);
    send(c, ID_DIRS, LB_RESETCONTENT, 0, 0);
    if !folder.is_empty() {
        send_text(c, ID_DIRS, LB_ADDSTRING, b"[..]");
    }
    for (name, is_dir) in names {
        if is_dir {
            let shown = [b"[", &name[..], b"]"].concat();
            send_text(c, ID_DIRS, LB_ADDSTRING, &shown);
        } else if matches_any(&pattern, &name) {
            send_text(c, ID_FILES, LB_ADDSTRING, &name);
        }
    }
    send_text(c, ID_PATH, WM_SETTEXT, &guest_path(&folder));
}

unsafe fn enter(c: *mut Cpu, folder: &[u8]) {
    state().dialog.folder = normalise(folder);
    state().dialog.pattern.clear();
    send_text(c, ID_NAME, WM_SETTEXT, b"");
    refresh(c);
}

/// Whether there is such a file or folder, and whether it is a folder.
fn lookup(relative: &[u8]) -> Option<bool> {
    file::find_existing(relative).map(|f| f.1)
}

unsafe fn warn(c: *mut Cpu, text: &[u8], kind: u32) -> u32 {
    let d = &state().dialog;
    let caption: &[u8] = if d.save { b"Save As" } else { b"Open" };
    dialog::message_box(c, d.hwnd, text, caption, kind)
}

unsafe fn end(c: *mut Cpu, result: u32) {
    let hwnd = state().dialog.hwnd;
    dialog::end(c, hwnd, result);
}

/// The name field's text: a pattern, a folder to enter, or the file (then the dialog ends).
unsafe fn accept(c: *mut Cpu) {
    let text = get_text(c, ID_NAME, WM_GETTEXT, 0);
    let t = text.trim_ascii();
    if t.is_empty() {
        return;
    }
    if t.iter().any(|&c| c == b'*' || c == b'?') {
        state().dialog.pattern = t.to_vec();
        refresh(c);
        return;
    }
    let (save, flags, ofn) = {
        let d = &state().dialog;
        (d.save, d.flags, d.ofn)
    };
    let absolute = t.get(1) == Some(&b':') || t.first() == Some(&b'\\');
    let relative = if absolute {
        let Some(r) = file::guest_rel(t) else {
            warn(c, b"The path is outside the program's folder.", 0x30);
            return;
        };
        r
    } else {
        let t: Vec<u8> = t
            .iter()
            .map(|&c| if c == b'\\' { b'/' } else { c })
            .collect();
        join(&state().dialog.folder, &t)
    };
    let mut relative = normalise(&relative);
    let mut found = lookup(&relative);
    if found == Some(true) {
        enter(c, &relative);
        return;
    }
    let name_at = |r: &[u8]| r.iter().rposition(|&c| c == b'/').map_or(0, |i| i + 1);
    let default_extension = cstr(ld32(ofn + 60)).unwrap_or_default();
    if found.is_none()
        && !relative[name_at(&relative)..].contains(&b'.')
        && !default_extension.is_empty()
    {
        relative.push(b'.');
        relative.extend_from_slice(default_extension);
        found = lookup(&relative);
    }
    let there = found.is_some();
    let full = guest_path(&relative);
    let ask = |what: &[u8]| [&full[..], what].concat();
    let parent = relative[..name_at(&relative).saturating_sub(1)].to_vec();
    let parent_there = parent.is_empty() || lookup(&parent) == Some(true);
    if !parent_there && (save || flags & (OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST) != 0) {
        warn(c, &ask(b"\nThe folder does not exist."), 0x30);
        return;
    }
    if !save && !there && flags & OFN_FILEMUSTEXIST != 0 {
        warn(c, &ask(b"\nFile not found.\nCheck the file name."), 0x30);
        return;
    }
    let create = !save && !there && flags & OFN_CREATEPROMPT != 0;
    if create && warn(c, &ask(b"\nThis file does not exist.\nCreate it?"), 0x34) != 6 {
        return;
    }
    let replace = save && there && flags & OFN_OVERWRITEPROMPT != 0;
    if replace
        && warn(
            c,
            &ask(b" already exists.\nDo you want to replace it?"),
            0x34,
        ) != 6
    {
        return;
    }
    // the result into OPENFILENAMEA
    let (buffer, room) = (ld32(ofn + 28), ld32(ofn + 32));
    if buffer == 0 || full.len() as u32 + 1 > room {
        state().error = 0x3003; // FNERR_BUFFERTOOSMALL: the size needed in the first word
        if buffer != 0 && room >= 2 {
            st16(buffer, full.len() as u16 + 1);
        }
        end(c, 0);
        return;
    }
    put_str(buffer, room, &full);
    let name = full.iter().rposition(|&c| c == b'\\').map_or(0, |i| i + 1);
    let dot = full[name..].iter().rposition(|&c| c == b'.');
    st16(ofn + 56, name as u16);
    st16(ofn + 58, dot.map_or(0, |d| name + d + 1) as u16);
    let (title, title_room) = (ld32(ofn + 36), ld32(ofn + 40));
    if title != 0 && title_room != 0 {
        put_str(title, title_room, &full[name..]);
    }
    let chosen = send(c, ID_TYPES, CB_GETCURSEL, 0, 0);
    if chosen as i32 >= 0 {
        st32(ofn + 24, chosen + 1);
    }
    state().last_folder = state().dialog.folder.clone();
    end(c, 1);
}

/// The selected entry of one of the lists.
unsafe fn selected(c: *mut Cpu, list: u32) -> Option<Vec<u8>> {
    let i = send(c, list, LB_GETCURSEL, 0, 0);
    ((i as i32) >= 0).then(|| get_text(c, list, LB_GETTEXT, i))
}

unsafe fn command(c: *mut Cpu, id: u32, code: u32) {
    match id {
        1 => accept(c), // IDOK
        2 => end(c, 0), // IDCANCEL
        ID_FILES if code == LBN_SELCHANGE || code == LBN_DBLCLK => {
            if let Some(name) = selected(c, ID_FILES) {
                send_text(c, ID_NAME, WM_SETTEXT, &name);
                if code == LBN_DBLCLK {
                    accept(c);
                }
            }
        }
        ID_DIRS if code == LBN_DBLCLK => {
            // "[name]"
            if let Some(shown) = selected(c, ID_DIRS).filter(|s| s.len() > 2) {
                let folder = join(&state().dialog.folder, &shown[1..shown.len() - 1]);
                enter(c, &folder);
            }
        }
        ID_TYPES if code == CBN_SELCHANGE => {
            state().dialog.pattern.clear();
            refresh(c);
        }
        _ => {}
    }
}

stdcall! {
    fn file_dialog_proc(cpu, hwnd, msg, wp, _lp) {
        if hwnd != state().dialog.hwnd || msg != WM_COMMAND {
            return (msg == WM_INITDIALOG).into();
        }
        command(cpu, wp & 0xffff, wp >> 16);
        1
    }
}

/// The folder to start in (the program's initial folder, the folder of the name it passes, or
/// the last dialog's) and the name.
fn start_folder(ofn: u32) -> (Vec<u8>, Vec<u8>) {
    let (mut initial, file_name) = (ld32(ofn + 44), ld32(ofn + 28));
    let mut folder = state().last_folder.clone();
    let mut name = cstr(file_name).unwrap_or_default().to_vec();
    if let Some(at) = name.iter().rposition(|&c| c == b'\\') {
        if let Some(r) = file::guest_rel(&name[..at]) {
            folder = r;
            initial = 0;
        }
        name.drain(..=at);
    }
    let wanted = cstr(initial).filter(|s| !s.is_empty());
    if let Some(r) = wanted.and_then(file::guest_rel) {
        folder = r;
    }
    if !folder.is_empty() && lookup(&folder) != Some(true) {
        folder.clear();
    }
    (folder, name)
}

unsafe fn file_dialog(c: *mut Cpu, ofn: u32, save: bool) -> u32 {
    state().error = 0;
    if !paint::desktop_active() {
        eprintln!("comdlg32: a file dialog without a desktop is cancelled");
        return 0;
    }
    let (folder, name) = start_folder(ofn);
    let (owner, filter, title) = (ld32(ofn + 4), ld32(ofn + 12), ld32(ofn + 48));
    let is_pattern = name.iter().any(|&c| c == b'*' || c == b'?');
    state().dialog = FileDialog {
        save,
        ofn,
        hwnd: 0,
        flags: ld32(ofn + 52),
        folder,
        pattern: if is_pattern { name.clone() } else { Vec::new() },
        filters: Vec::new(),
    };
    let caption: &[u8] =
        cstr(title)
            .filter(|s| !s.is_empty())
            .unwrap_or(if save { b"Save As" } else { b"Open" });
    let proc = imports::address("COMDLG32_PROC", "FileDlgProc");
    let hwnd = dialog::make(c, owner, caption, 430, 290, proc);
    if hwnd == 0 {
        return 0;
    }
    state().dialog.hwnd = hwnd;
    let pick = |a: &'static [u8], b: &'static [u8]| if save { a } else { b };
    let add = |class: &[u8], text: &[u8], style: u32, rect, id| {
        dialog::add_item(c, hwnd, class, text, style, rect, id)
    };
    let list_style = WS_BORDER | WS_VSCROLL | WS_TABSTOP | 0x1; // LBS_NOTIFY
    add(b"Static", b"File &name:", 0, (10, 8, 190, 16), 0xffff);
    // ES_AUTOHSCROLL
    let edit = add(
        b"Edit",
        b"",
        WS_BORDER | WS_TABSTOP | WS_GROUP | 0x80,
        (10, 26, 190, 22),
        ID_NAME,
    );
    add(b"ListBox", b"", list_style, (10, 52, 190, 160), ID_FILES);
    add(b"Static", b"&Folders:", WS_GROUP, (215, 8, 205, 16), 0xffff);
    // SS_NOPREFIX | SS_LEFTNOWORDWRAP
    add(b"Static", b"", 0x80 | 0xc, (215, 28, 205, 16), ID_PATH);
    add(b"ListBox", b"", list_style, (215, 52, 205, 160), ID_DIRS);
    add(
        b"Static",
        pick(b"Save as &type:", b"Files of &type:"),
        WS_GROUP,
        (10, 222, 190, 16),
        0xffff,
    );
    // CBS_DROPDOWNLIST
    let types = add(
        b"ComboBox",
        b"",
        WS_VSCROLL | WS_TABSTOP | 0x3,
        (10, 240, 190, 150),
        ID_TYPES,
    );
    // BS_DEFPUSHBUTTON
    add(
        b"Button",
        pick(b"&Save", b"&Open"),
        WS_TABSTOP | WS_GROUP | 0x1,
        (345, 222, 75, 23),
        1,
    );
    add(b"Button", b"Cancel", WS_TABSTOP, (345, 252, 75, 23), 2);
    // the types: pairs of description and patterns, ending with an empty one
    let mut p = filter;
    while p != 0 && ld8(p) != 0 && state().dialog.filters.len() < FILTERS {
        let description = cstr(p).unwrap_or_default().to_vec();
        let patterns_at = p + description.len() as u32 + 1;
        let patterns = cstr(patterns_at).unwrap_or_default().to_vec();
        p = patterns_at + patterns.len() as u32 + 1;
        state().dialog.filters.push(patterns);
        send_text(c, ID_TYPES, CB_ADDSTRING, &description);
    }
    if state().dialog.filters.is_empty() {
        state().dialog.filters.push(b"*.*".to_vec());
        send_text(c, ID_TYPES, CB_ADDSTRING, b"All files (*.*)");
    }
    let index = ld32(ofn + 24) as usize;
    let count = state().dialog.filters.len();
    let chosen = if (1..=count).contains(&index) {
        index - 1
    } else {
        0
    };
    window::send(c, types, CB_SETCURSEL, chosen as u32, 0);
    refresh(c);
    if !is_pattern {
        send_text(c, ID_NAME, WM_SETTEXT, &name);
    }
    let r = dialog::run_made(c, hwnd, owner, edit);
    state().dialog.hwnd = 0;
    r
}

stdcall! {
    fn get_open_file_name(cpu, ofn) { file_dialog(cpu, ofn, false) }
    fn get_save_file_name(cpu, ofn) { file_dialog(cpu, ofn, true) }
    // The name without its folder; 0, or the size needed.
    fn get_file_title(cpu, path, buffer, size) {
        let path = cstr(path).unwrap_or_default();
        let t = path.rsplit(|&c| c == b'\\' || c == b'/' || c == b':').next().unwrap_or_default();
        let need = t.len() as u32 + 1;
        if t.is_empty() {
            return u32::MAX;
        }
        if buffer == 0 || (size & 0xffff) < need {
            return need;
        }
        put_str(buffer, size & 0xffff, t);
        0
    }
    fn comm_dlg_extended_error(cpu) { state().error }
}

pub fn register_all() {
    register(
        "comdlg32.dll",
        &[
            ("GetOpenFileNameA", get_open_file_name),
            ("GetSaveFileNameA", get_save_file_name),
            ("GetFileTitleA", get_file_title),
            ("CommDlgExtendedError", comm_dlg_extended_error),
        ],
    );
    register("COMDLG32_PROC", &[("FileDlgProc", file_dialog_proc)]);
}
