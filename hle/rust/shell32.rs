// SPDX-License-Identifier: MIT
//! SHELL32: `ShellExecuteA`, which games use to open their web site or manual. Nothing is
//! started from here; the call reports success so the game goes on. Also what MFC programs ask
//! for: file information, icons and dropped files (none). The printer spooler (WINSPOOL.DRV)
//! is here too: there are no printers.

use crate::api::*;

stdcall! {
    fn shell_execute(c, _hwnd, op, file, _params, _dir, _show) {
        let op = if op == 0 { "open".to_string() } else { text(op) };
        eprintln!("ShellExecuteA({op}, \"{}\"): not started", text(file));
        42
    }
    // SHELLEXECUTEINFOA: hInstApp (at +32) says success, no process.
    fn shell_execute_ex(c, info) {
        eprintln!("ShellExecuteExA(\"{}\"): not started", text(ld32(info + 16)));
        st32(info + 32, 42);
        if ld32(info + 4) & 0x40 != 0 {
            st32(info + 56, 0); // SEE_MASK_NOCLOSEPROCESS: no process handle
        }
        1
    }
    fn get_file_info(c, _path, _attributes, _info, _size, _flags) { 0 }
    fn drag_accept_files(c, _hwnd, _accept) { 0 }
    fn drag_query_file(c, _drop, _index, _buffer, _size) { 0 }
    fn drag_finish(c, _drop) { 0 }
    fn extract_icon(c, _instance, _file, _index) { 0 }
    fn open_printer(c, _name, _handle, _defaults) {
        set_last_error(1801); // ERROR_INVALID_PRINTER_NAME
        0
    }
    fn close_printer(c, _printer) { 1 }
    fn document_properties(c, _hwnd, _printer, _name, _out, _in, _mode) { u32::MAX }
}

#[no_mangle]
pub extern "C" fn rc_hle_shell32() {
    register(
        "SHELL32.dll",
        &[
            ("SHGetFileInfoA", get_file_info),
            ("DragAcceptFiles", drag_accept_files),
            ("DragQueryFileA", drag_query_file),
            ("DragFinish", drag_finish),
            ("ExtractIconA", extract_icon),
            ("ShellExecuteExA", shell_execute_ex),
            ("ShellExecuteA", shell_execute),
        ],
    );
    register(
        "WINSPOOL.DRV",
        &[
            ("OpenPrinterA", open_printer),
            ("ClosePrinter", close_printer),
            ("DocumentPropertiesA", document_properties),
        ],
    );
}
