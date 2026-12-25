// SPDX-License-Identifier: MIT
//! Winsock (wsock32.dll and ws2_32.dll, by name and by ordinal): a machine without a network.
//!
//! `WSAStartup` succeeds and the host has a name, so code that only asks (the C2 engine's lobby
//! set-up) goes on; sockets cannot be created (`WSAENETDOWN`), so every connection attempt fails
//! the way it fails offline. (Network games go through DirectPlay.)

use crate::api::*;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

const INVALID_SOCKET: u32 = u32::MAX;
const SOCKET_ERROR: u32 = u32::MAX;
const WSAENETDOWN: u32 = 10050;
const WSAENOTSOCK: u32 = 10038;
const WSAHOST_NOT_FOUND: u32 = 11001;
const WSAEFAULT: u32 = 10014;

static LAST_ERROR: AtomicU32 = AtomicU32::new(0);
/// The buffer `inet_ntoa` returns.
static NTOA: AtomicU32 = AtomicU32::new(0);

fn fail(error: u32, result: u32) -> u32 {
    LAST_ERROR.store(error, Relaxed);
    result
}

/// "a.b.c.d" in network byte order.
fn parse_address(s: &[u8]) -> Option<u32> {
    let mut parts = std::str::from_utf8(s).ok()?.split('.');
    let mut a = [0u8; 4];
    for b in &mut a {
        *b = parts.next()?.parse().ok()?;
    }
    parts.next().is_none().then_some(u32::from_le_bytes(a))
}

stdcall! {
    fn startup(c, version, data) {
        if data != 0 {
            bytes(data, 400).fill(0);
            st16(data, version as u16);
            st16(data + 2, 0x0202);
            put_str(data + 4, 257, b"WinSock 2.0");
            put_str(data + 261, 129, b"Offline");
            st16(data + 390, 64); // iMaxSockets
        }
        0
    }
    fn cleanup(c) { 0 }
    fn get_last_error(c) { LAST_ERROR.load(Relaxed) }
    fn set_error(c, e) { fail(e, 0) }
    fn socket(c, _family, _kind, _protocol) { fail(WSAENETDOWN, INVALID_SOCKET) }
    // Calls on a socket, which cannot exist.
    fn closesocket(c, _s) { fail(WSAENOTSOCK, SOCKET_ERROR) }
    fn not_a_socket2(c, _a, _b) { fail(WSAENOTSOCK, SOCKET_ERROR) }
    fn not_a_socket3(c, _a, _b, _d) { fail(WSAENOTSOCK, SOCKET_ERROR) }
    fn not_a_socket4(c, _a, _b, _d, _e) { fail(WSAENOTSOCK, SOCKET_ERROR) }
    fn not_a_socket5(c, _a, _b, _d, _e, _f) { fail(WSAENOTSOCK, SOCKET_ERROR) }
    fn not_a_socket6(c, _a, _b, _d, _e, _f, _g) { fail(WSAENOTSOCK, SOCKET_ERROR) }
    // Nothing is ever ready.
    fn select(c, _n, read, write, except, _timeout) {
        for set in [read, write, except] {
            if set != 0 {
                st32(set, 0); // fd_count
            }
        }
        0
    }
    fn fd_is_set(c, s, set) {
        let n = if set != 0 { ld32(set).min(64) } else { 0 };
        u32::from((0..n).any(|i| ld32(set + 4 + 4 * i) == s))
    }
    fn htons(c, v) { u32::from((v as u16).swap_bytes()) }
    fn htonl(c, v) { v.swap_bytes() }
    fn inet_addr(c, s) { cstr(s).and_then(parse_address).unwrap_or(u32::MAX) }
    fn inet_ntoa(c, a) {
        let mut buf = NTOA.load(Relaxed);
        if buf == 0 {
            buf = vm::heap_alloc(0, 16, true);
            NTOA.store(buf, Relaxed);
        }
        let [a, b, d, e] = a.to_le_bytes();
        put_str(buf, 16, format!("{a}.{b}.{d}.{e}").as_bytes());
        buf
    }
    fn gethostname(c, buffer, size) {
        let name = b"cultures";
        if size as usize <= name.len() {
            return fail(WSAEFAULT, SOCKET_ERROR);
        }
        put_str(buffer, size, name);
        0
    }
    // There is no network to ask.
    fn gethostbyname(c, _name) { fail(WSAHOST_NOT_FOUND, 0) }
}

#[no_mangle]
pub extern "C" fn rc_hle_wsock() {
    // Ordinals of wsock32 and of ws2_32: they agree except at 10 to 12.
    let defs: [(u32, u32, &str, GuestFn); 29] = [
        (1, 1, "accept", not_a_socket3),
        (2, 2, "bind", not_a_socket3),
        (3, 3, "closesocket", closesocket),
        (4, 4, "connect", not_a_socket3),
        (6, 6, "getsockname", not_a_socket3),
        (7, 7, "getsockopt", not_a_socket5),
        (8, 8, "htonl", htonl),
        (9, 9, "htons", htons),
        (12, 10, "ioctlsocket", not_a_socket3),
        (10, 11, "inet_addr", inet_addr),
        (11, 12, "inet_ntoa", inet_ntoa),
        (13, 13, "listen", not_a_socket2),
        (14, 14, "ntohl", htonl),
        (15, 15, "ntohs", htons),
        (16, 16, "recv", not_a_socket4),
        (17, 17, "recvfrom", not_a_socket6),
        (18, 18, "select", select),
        (19, 19, "send", not_a_socket4),
        (20, 20, "sendto", not_a_socket6),
        (21, 21, "setsockopt", not_a_socket5),
        (22, 22, "shutdown", not_a_socket2),
        (23, 23, "socket", socket),
        (52, 52, "gethostbyname", gethostbyname),
        (57, 57, "gethostname", gethostname),
        (111, 111, "WSAGetLastError", get_last_error),
        (112, 112, "WSASetLastError", set_error),
        (115, 115, "WSAStartup", startup),
        (116, 116, "WSACleanup", cleanup),
        (151, 151, "__WSAFDIsSet", fd_is_set),
    ];
    for (ord1, ord2, name, f) in defs {
        register("wsock32.dll", &[(name, f), (&format!("#{ord1}"), f)]);
        register("ws2_32.dll", &[(name, f), (&format!("#{ord2}"), f)]);
    }
}
