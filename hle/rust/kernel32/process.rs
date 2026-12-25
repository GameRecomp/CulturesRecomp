// SPDX-License-Identifier: MIT
//! The process, its threads, modules, the environment, time, thread-local storage and critical
//! sections. Guest threads run one at a time, so critical sections and interlocked operations
//! need no host synchronisation.

use super::*;
use crate::api::*;
use rc_runtime::{clock, imports, process, thread};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;

/// Pseudo module handles for DLLs we answer for: high, aligned, unmapped.
const MODULE_BASE: u32 = 0x7a00_0000;
const KNOWN_MODULES: [&str; 20] = [
    "KERNEL32", "USER32", "GDI32", "DDRAW", "MSS32", "BINKW32", "ADVAPI32", "WINMM", "OLE32",
    "VERSION", "DINPUT", "DSOUND", "SHELL32", "WSOCK32", "WS2_32", "DPLAYX", "DPNET", "COMCTL32",
    "COMDLG32", "WINSPOOL",
];
const TLS_SLOTS: u32 = 64;
const ENV_MAX: usize = 64;

/// The DLL we answer for that a path names.
fn module_index(name: &[u8]) -> Option<u32> {
    let base = name.rsplit(|&b| b == b'\\').next().unwrap_or(name);
    let base = base
        .iter()
        .rposition(|&b| b == b'.')
        .map_or(base, |i| &base[..i]);
    KNOWN_MODULES
        .iter()
        .position(|m| base.eq_ignore_ascii_case(m.as_bytes()))
        .map(|i| i as u32)
}

fn module_handle(name: u32) -> Option<u32> {
    let name = cstr(name)?;
    process::find_module(name)
        .map(|m| m.module.base)
        .or_else(|| module_index(name).map(|i| MODULE_BASE + 0x10_0000 * i))
}

fn loaded_at(base: u32) -> Option<&'static process::Loaded> {
    process::modules()
        .into_iter()
        .find(|m| m.module.base == base)
}

fn info() -> &'static process::ProcessInfo {
    &process::rc_proc
}

/// The date: the host's, or with the virtual clock a fixed one (2003-06-01, midnight) plus its
/// time, so that runs repeat. In 100 ns since 1601.
fn now_filetime() -> u64 {
    const TO_1970: u64 = 116_444_736_000_000_000;
    if clock::is_virtual() {
        return TO_1970 + (1_054_425_600 * 1000 + clock::peek_ms()) * 10_000;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    TO_1970 + secs * 10_000_000
}

/// SYSTEMTIME from a FILETIME value.
fn put_systemtime(st: u32, ft: u64) {
    let ms_all = ft / 10_000;
    let days = (ms_all / 86_400_000) as i64;
    let ms_day = (ms_all % 86_400_000) as u32;
    let weekday = (days + 1) % 7; // 1601-01-01 was a Monday
                                  // Days since 1601-01-01 to a civil date.
    let z = days - 134_774 + 719_468; // to days since 0000-03-01
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let fields = [
        y as u32,
        m as u32,
        weekday as u32,
        d as u32,
        ms_day / 3_600_000,
        ms_day / 60_000 % 60,
        ms_day / 1000 % 60,
        ms_day % 1000,
    ];
    for (i, v) in fields.into_iter().enumerate() {
        st16(st + 2 * i as u32, v as u16);
    }
}

/// SYSTEMTIME at `st` as a FILETIME.
fn get_systemtime(st: u32) -> u64 {
    let f = |i: u32| i64::from(ld16(st + 2 * i));
    let (mut y, m, d) = (f(0), f(1), f(3));
    y -= i64::from(m <= 2);
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468; // since 1970-01-01
    let ms = ((f(4) * 3600 + f(5) * 60 + f(6)) * 1000) + f(7);
    // 1601 to 1970: 134774 days
    (((days + 134_774) * 86_400_000 + ms) as u64).wrapping_mul(10_000)
}

fn filetime(p: u32) -> u64 {
    u64::from(ld32(p)) | u64::from(ld32(p + 4)) << 32
}

fn put64(p: u32, v: u64) {
    st32(p, v as u32);
    st32(p + 4, (v >> 32) as u32);
}

/// `GetDateFormatA` and `GetTimeFormatA`: the time given or now, in the US formats
/// ("M/d/yyyy", "h:mm:ss tt"; `DATE_LONGDATE` as "dddd, MMMM dd, yyyy"); pictures in `format`
/// are not interpreted.
fn date_time(date: bool, flags: u32, time: u32, out: u32, size: u32) -> u32 {
    const DAYS: [&str; 7] = [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ];
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let mut temporary = 0;
    let st = if time != 0 {
        time
    } else {
        temporary = vm::heap_alloc(0, 16, true);
        put_systemtime(temporary, now_filetime());
        temporary
    };
    let f = |i: u32| u32::from(ld16(st + 2 * i));
    let (y, mo, dow, d) = (f(0), f(1), f(2), f(3));
    let (h, mi, se) = (f(4), f(5), f(6));
    let s = if date && flags & 2 != 0 {
        let day = DAYS[(dow % 7) as usize];
        let month = MONTHS[((mo + 11) % 12) as usize];
        format!("{day}, {month} {d:02}, {y}")
    } else if date {
        format!("{mo}/{d}/{y}")
    } else {
        let hour = if h % 12 != 0 { h % 12 } else { 12 };
        let half = if h < 12 { "AM" } else { "PM" };
        format!("{hour}:{mi:02}:{se:02} {half}")
    };
    if temporary != 0 {
        vm::heap_free(temporary);
    }
    let n = s.len() as u32 + 1;
    if size == 0 {
        return n;
    }
    if size < n {
        set_last_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    put_str(out, size, s.as_bytes());
    n
}

struct Environment {
    /// `NAME=value`
    variables: Vec<Vec<u8>>,
    block_a: u32,
    block_w: u32,
}

static ENVIRONMENT: Mutex<Option<Environment>> = Mutex::new(None);

fn environment<R>(f: impl FnOnce(&mut Environment) -> R) -> R {
    let mut e = lock(&ENVIRONMENT);
    f(e.get_or_insert_with(|| Environment {
        variables: [
            "ALLUSERSPROFILE=C:\\Documents and Settings\\All Users",
            "COMSPEC=C:\\WINDOWS\\system32\\cmd.exe",
            "OS=Windows_NT",
            "PATH=C:\\WINDOWS\\system32;C:\\WINDOWS",
            "SYSTEMROOT=C:\\WINDOWS",
            "TEMP=C:\\WINDOWS\\TEMP",
            "TMP=C:\\WINDOWS\\TEMP",
            "WINDIR=C:\\WINDOWS",
        ]
        .iter()
        .map(|s| s.as_bytes().to_vec())
        .collect(),
        block_a: 0,
        block_w: 0,
    }))
}

impl Environment {
    fn find(&self, name: &[u8]) -> Option<usize> {
        self.variables.iter().position(|v| {
            v.len() > name.len()
                && v[name.len()] == b'='
                && v[..name.len()].eq_ignore_ascii_case(name)
        })
    }

    /// The block of all variables, in characters of one or two bytes.
    fn block(&mut self, wide: bool) -> u32 {
        let cached = if wide { self.block_w } else { self.block_a };
        if cached != 0 {
            return cached;
        }
        let mut block: Vec<u8> = self
            .variables
            .iter()
            .flat_map(|v| v.iter().copied().chain([0]))
            .chain([0])
            .collect();
        if wide {
            block = block.iter().flat_map(|&b| [b, 0]).collect();
        }
        let p = process::alloc(block.len() as u32);
        bytes(p, block.len()).copy_from_slice(&block);
        if wide {
            self.block_w = p;
        } else {
            self.block_a = p;
        }
        p
    }
}

static TLS_USED: AtomicU64 = AtomicU64::new(0);
static ERROR_MODE: AtomicU32 = AtomicU32::new(0);

fn tls_slot(i: u32) -> u32 {
    thread::tib() + 0xe10 + 4 * i
}

/// A step of the program that lets other threads run: code waiting for a thread typically looks
/// at the time while it waits.
fn tick() -> u64 {
    thread::yield_now();
    thread::poll();
    clock::ticks_ms()
}

fn interlocked(p: u32, f: impl FnOnce(u32) -> u32) -> (u32, u32) {
    let old = ld32(p);
    let new = f(old);
    st32(p, new);
    (old, new)
}

stdcall! {
    fn get_version(c) { 0x0a28_0105 } // Windows XP SP3: 5.1, build 2600
    fn get_version_ex(c, p) {
        if ld32(p) < 148 {
            set_last_error(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        for (at, v) in [(4, 5), (8, 1), (12, 2600), (16, 2)] {
            st32(p + at, v); // VER_PLATFORM_WIN32_NT
        }
        bytes(p + 20, 128).fill(0);
        put_str(p + 20, 128, b"Service Pack 3");
        1
    }
    fn get_command_line(c) { info().cmdline.load(Relaxed) }
    fn get_startup_info(c, p) {
        bytes(p, 68).fill(0);
        st32(p, 68);
        0
    }
    fn get_module_handle(c, name) {
        if name == 0 {
            return info().image_base.load(Relaxed);
        }
        module_handle(name).unwrap_or_else(|| {
            set_last_error(ERROR_MOD_NOT_FOUND);
            0
        })
    }
    fn load_library(c, name) {
        module_handle(name).unwrap_or_else(|| {
            eprintln!("LoadLibraryA(\"{}\"): not provided", text(name));
            set_last_error(ERROR_MOD_NOT_FOUND);
            0
        })
    }
    fn free_library(c, _module) { 1 }
    fn get_proc_address(c, module, name) {
        let fail = || {
            set_last_error(ERROR_PROC_NOT_FOUND);
            0
        };
        let wanted = if name < 0x10000 {
            format!("#{name}").into_bytes()
        } else {
            cstr(name).unwrap_or_default().to_vec()
        };
        if let Some(m) = loaded_at(module) {
            return m.export(&wanted).unwrap_or_else(fail);
        }
        let dll = module
            .checked_sub(MODULE_BASE)
            .filter(|off| off % 0x10_0000 == 0)
            .and_then(|off| KNOWN_MODULES.get((off / 0x10_0000) as usize));
        match dll {
            Some(dll) if name >= 0x10000 => imports::address(dll, &String::from_utf8_lossy(&wanted)),
            _ => fail(),
        }
    }
    fn get_module_file_name(c, module, buffer, n) {
        let other = (module != 0 && module != info().image_base.load(Relaxed))
            .then(|| loaded_at(module))
            .flatten();
        match other {
            Some(m) => {
                let path = [guest_dir().unwrap_or_default(), b"\\", m.name()].concat();
                put_str(buffer, n, &path)
            }
            None => {
                let path = cstr(info().module_path.load(Relaxed)).unwrap_or_default().to_vec();
                put_str(buffer, n, &path)
            }
        }
    }
    fn get_windows_directory(c, buffer, size) { put_str(buffer, size, b"C:\\WINDOWS") }
    fn get_system_directory(c, buffer, size) { put_str(buffer, size, b"C:\\WINDOWS\\system32") }
    fn set_error_mode(c, mode) { ERROR_MODE.swap(mode, Relaxed) }
    fn get_current_process_id(c) { 1 }
    // The performance counter runs at 1 MHz on the process clock (virtual in scripted runs).
    fn query_performance_frequency(c, out) {
        put64(out, 1_000_000);
        1
    }
    fn query_performance_counter(c, out) {
        put64(out, tick() * 1000);
        1
    }
    fn exit_process(c, code) { process::exit(code) }
    fn terminate_process(c, which, code) {
        if which == u32::MAX {
            process::exit(code);
        }
        0
    }
    fn fatal_app_exit(c, _action, message) {
        eprintln!("FatalAppExitA: {}", text(message));
        process::exit(255)
    }
    fn get_current_process(c) { u32::MAX }
    fn get_current_thread(c) { u32::MAX - 1 }
    fn get_current_thread_id(c) { thread::id() }
    fn create_thread(c, _security, stack, start, param, flags, id_out) {
        let Some((h, id)) = thread::create(start, param, stack) else {
            set_last_error(ERROR_NOT_ENOUGH_MEMORY);
            return 0;
        };
        if flags & 4 != 0 {
            thread::suspend(h, 1); // CREATE_SUSPENDED: until ResumeThread
        }
        if id_out != 0 {
            st32(id_out, id);
        }
        h
    }
    fn resume_thread(c, h) { thread::suspend(h, -1).unwrap_or(u32::MAX) }
    fn suspend_thread(c, h) { thread::suspend(h, 1).unwrap_or(u32::MAX) }
    fn get_last_error(c) { rc_runtime::ffi::rc_last_error.load(Relaxed) }
    fn set_last_error_a(c, e) {
        set_last_error(e);
        0
    }
    fn tls_alloc(c) {
        let used = TLS_USED.load(Relaxed);
        let i = used.trailing_ones();
        if i >= TLS_SLOTS {
            return u32::MAX;
        }
        TLS_USED.store(used | 1 << i, Relaxed);
        st32(tls_slot(i), 0);
        i
    }
    fn tls_free(c, i) {
        if i < TLS_SLOTS {
            TLS_USED.fetch_and(!(1 << i), Relaxed);
        }
        (i < TLS_SLOTS).into()
    }
    fn tls_get_value(c, i) {
        set_last_error(ERROR_SUCCESS);
        if i < TLS_SLOTS { ld32(tls_slot(i)) } else { 0 }
    }
    fn tls_set_value(c, i, v) {
        if i < TLS_SLOTS {
            st32(tls_slot(i), v);
        }
        (i < TLS_SLOTS).into()
    }
    fn initialize_critical_section(c, p) {
        bytes(p, 24).fill(0);
        st32(p + 4, u32::MAX); // LockCount
        0
    }
    fn critical_section_nop(c, _p) { 0 }
    fn interlocked_increment(c, p) { interlocked(p, |v| v.wrapping_add(1)).1 }
    fn interlocked_decrement(c, p) { interlocked(p, |v| v.wrapping_sub(1)).1 }
    fn interlocked_exchange(c, p, v) { interlocked(p, |_| v).0 }
    fn get_tick_count(c) { tick() as u32 }
    fn sleep(c, ms) {
        thread::sleep(ms);
        0
    }
    fn system_time_to_file_time(c, st, ft) {
        put64(ft, get_systemtime(st));
        1
    }
    fn compare_file_time(c, a, b) { filetime(a).cmp(&filetime(b)) as i32 as u32 }
    fn get_date_format(c, _locale, flags, time, _format, out, size) {
        date_time(true, flags, time, out, size)
    }
    fn get_time_format(c, _locale, flags, time, _format, out, size) {
        date_time(false, flags, time, out, size)
    }
    fn get_computer_name(c, buffer, size) {
        let name = b"CULTURES";
        let n = name.len() as u32;
        if ld32(size) <= n {
            st32(size, n + 1);
            set_last_error(111); // ERROR_BUFFER_OVERFLOW
            return 0;
        }
        put_str(buffer, n + 1, name);
        st32(size, n);
        1
    }
    // Guest threads take turns; their priorities change nothing.
    fn set_thread_priority(c, _thread, _priority) { 1 }
    fn lstrlen(c, s) { cstr(s).map_or(0, <[u8]>::len) as u32 }
    // Local time is UTC here (GetTimeZoneInformation says so).
    fn get_system_time(c, st) {
        put_systemtime(st, now_filetime());
        0
    }
    fn file_time_to_system_time(c, ft, st) {
        put_systemtime(st, filetime(ft));
        1
    }
    fn file_time_to_local_file_time(c, from, to) {
        put64(to, filetime(from));
        1
    }
    // No MMX, SSE or 3DNow!: programs take their plain x86 paths, which is what the lifter
    // models.
    fn is_processor_feature_present(c, _feature) { 0 }
    fn set_unhandled_exception_filter(c, _filter) { 0 }
    // No message texts here.
    fn format_message(c, _flags, _source, _id, _language, _buffer, _size, _args) { 0 }
    fn output_debug_string(c, s) {
        if s != 0 && trace(c"debug") {
            eprintln!("[debug] {}", text(s));
        }
        0
    }
    // TIME_ZONE_ID_UNKNOWN: no daylight saving.
    fn get_time_zone_information(c, p) {
        bytes(p, 172).fill(0);
        0
    }
    fn get_environment_strings(c) { environment(|e| e.block(false)) }
    fn get_environment_strings_w(c) { environment(|e| e.block(true)) }
    fn free_environment_strings(c, _block) { 1 }
    fn get_environment_variable(c, name, buffer, size) {
        let name = cstr(name).unwrap_or_default();
        let value = environment(|e| {
            e.find(name).map(|i| e.variables[i][name.len() + 1..].to_vec())
        });
        let Some(value) = value else {
            set_last_error(ERROR_ENVVAR_NOT_FOUND);
            return 0;
        };
        let length = value.len() as u32;
        if length + 1 > size {
            return length + 1;
        }
        put_str(buffer, size, &value)
    }
    fn set_environment_variable(c, name, value) {
        let name = cstr(name).unwrap_or_default();
        environment(|e| {
            let at = e.find(name);
            let Some(value) = cstr(value) else {
                if let Some(i) = at {
                    e.variables.remove(i);
                }
                return 1;
            };
            let new = [name, b"=", value].concat();
            match at {
                Some(i) => e.variables[i] = new,
                None if e.variables.len() < ENV_MAX => e.variables.push(new),
                None => return 0,
            }
            1
        })
    }
    fn set_console_ctrl_handler(c, _handler, _add) { 1 }
    // EXCEPTION_EXECUTE_HANDLER: the process ends.
    fn unhandled_exception_filter(c, _info) {
        eprintln!("UnhandledExceptionFilter: the program crashed");
        1
    }
    fn raise_exception(cpu, code, flags, _count, _arguments) {
        fatal(&format!(
            "RaiseException({code:#x}, flags {flags:#x}) from {:#010x}: structured exceptions are not modelled yet",
            ld32(cpu.r[ESP])
        ))
    }
    fn rtl_unwind(cpu, _frame, _target, _record, _value) {
        fatal(&format!(
            "RtlUnwind from {:#010x}: structured exceptions are not modelled yet",
            ld32(cpu.r[ESP])
        ))
    }
}

pub fn register_all() {
    register(
        "KERNEL32.dll",
        &[
            ("GetVersion", get_version),
            ("GetSystemTime", get_system_time),
            ("SystemTimeToFileTime", system_time_to_file_time),
            ("CompareFileTime", compare_file_time),
            ("GetDateFormatA", get_date_format),
            ("GetTimeFormatA", get_time_format),
            ("GetComputerNameA", get_computer_name),
            ("lstrlenA", lstrlen),
            ("SetThreadPriority", set_thread_priority),
            ("GetLocalTime", get_system_time),
            ("FileTimeToSystemTime", file_time_to_system_time),
            ("FileTimeToLocalFileTime", file_time_to_local_file_time),
            (
                "SetUnhandledExceptionFilter",
                set_unhandled_exception_filter,
            ),
            ("IsProcessorFeaturePresent", is_processor_feature_present),
            ("FormatMessageA", format_message),
            ("OutputDebugStringA", output_debug_string),
            ("InterlockedExchange", interlocked_exchange),
            ("GetVersionExA", get_version_ex),
            ("GetCommandLineA", get_command_line),
            ("GetStartupInfoA", get_startup_info),
            ("GetModuleHandleA", get_module_handle),
            ("LoadLibraryA", load_library),
            ("FreeLibrary", free_library),
            ("GetProcAddress", get_proc_address),
            ("GetModuleFileNameA", get_module_file_name),
            ("GetWindowsDirectoryA", get_windows_directory),
            ("GetSystemDirectoryA", get_system_directory),
            ("SetErrorMode", set_error_mode),
            ("GetCurrentProcessId", get_current_process_id),
            ("QueryPerformanceFrequency", query_performance_frequency),
            ("QueryPerformanceCounter", query_performance_counter),
            ("ExitProcess", exit_process),
            ("TerminateProcess", terminate_process),
            ("FatalAppExitA", fatal_app_exit),
            ("GetCurrentProcess", get_current_process),
            ("GetCurrentThread", get_current_thread),
            ("GetCurrentThreadId", get_current_thread_id),
            ("CreateThread", create_thread),
            ("ResumeThread", resume_thread),
            ("SuspendThread", suspend_thread),
            ("GetLastError", get_last_error),
            ("SetLastError", set_last_error_a),
            ("TlsAlloc", tls_alloc),
            ("TlsFree", tls_free),
            ("TlsGetValue", tls_get_value),
            ("TlsSetValue", tls_set_value),
            ("InitializeCriticalSection", initialize_critical_section),
            ("DeleteCriticalSection", critical_section_nop),
            ("EnterCriticalSection", critical_section_nop),
            ("LeaveCriticalSection", critical_section_nop),
            ("InterlockedIncrement", interlocked_increment),
            ("InterlockedDecrement", interlocked_decrement),
            ("GetTickCount", get_tick_count),
            ("Sleep", sleep),
            ("GetTimeZoneInformation", get_time_zone_information),
            ("GetEnvironmentStrings", get_environment_strings),
            ("GetEnvironmentStringsW", get_environment_strings_w),
            ("FreeEnvironmentStringsA", free_environment_strings),
            ("FreeEnvironmentStringsW", free_environment_strings),
            ("GetEnvironmentVariableA", get_environment_variable),
            ("SetEnvironmentVariableA", set_environment_variable),
            ("SetConsoleCtrlHandler", set_console_ctrl_handler),
            ("UnhandledExceptionFilter", unhandled_exception_filter),
            ("RaiseException", raise_exception),
            ("RtlUnwind", rtl_unwind),
        ],
    );
}
