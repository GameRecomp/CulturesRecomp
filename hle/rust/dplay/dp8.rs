// SPDX-License-Identifier: MIT
//! DirectPlay 8 (dpnet): `IDirectPlay8Peer` and `IDirectPlay8Address` for the C2 engine's
//! CDPNet. One service provider, TCP/IP.
//!
//! DirectPlay 8 tells the game everything through its message handler (`DPN_MSGID_*`): players
//! arriving and leaving, data received, hosts found, asynchronous operations completing. The
//! messages wait in a queue and are handed to the handler at the message pump and at the end of
//! the calls that make them (never while the handler runs). Asynchronous calls return
//! `DPNSUCCESS_PENDING` and a handle; their completion is such a message.
//!
//! Each machine has one player. Its data on the network: u32 size of the peer info data, the
//! peer info data (`SetPeerInfo`), the connect data (`Connect`), which the host shows the game
//! in `DPN_MSGID_INDICATE_CONNECT`.

use super::net::{self, Event, Net, Player, Session, APPDATA};
use crate::api::*;
use crate::c;
use rc_runtime::imports;
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

const PEER: &str = "DPNET_COM";
const ADDRESS: &str = "DPNADDR_COM";

const DPN_OK: u32 = 0;
const SUCCESS_PENDING: u32 = 0x0015_800e;
const SUCCESS_EQUAL: u32 = 0x0015_8005;
const SUCCESS_NOTEQUAL: u32 = 0x0015_800a;
const ERR_GENERIC: u32 = 0x8000_4005;
const ERR_INVALIDPARAM: u32 = 0x8007_0057;
const ERR_BUFFERTOOSMALL: u32 = 0x8015_8100;
const ERR_CONNECTIONLOST: u32 = 0x8015_8160;
const ERR_DOESNOTEXIST: u32 = 0x8015_8180;
const ERR_HOSTTERMINATEDSESSION: u32 = 0x8015_8270;
const ERR_INVALIDPLAYER: u32 = 0x8015_83b0;
const ERR_NOCONNECTION: u32 = 0x8015_8400;
const ERR_USERCANCEL: u32 = 0x8015_8580;
const OP_SYNC: u32 = 0x8000_0000;

const SEND_NOCOMPLETE: u32 = 0x2;
const SEND_NOLOOPBACK: u32 = 0x20;
const PLAYER_LOCAL: u32 = 0x2;
const PLAYER_HOST: u32 = 0x4;

// DPN_MSGID_*
const MSG_APPLICATION_DESC: u32 = 0xffff_0002;
const MSG_ASYNC_OP_COMPLETE: u32 = 0xffff_0003;
const MSG_CONNECT_COMPLETE: u32 = 0xffff_0005;
const MSG_CREATE_PLAYER: u32 = 0xffff_0007;
const MSG_DESTROY_PLAYER: u32 = 0xffff_0009;
const MSG_ENUM_HOSTS_RESPONSE: u32 = 0xffff_000b;
const MSG_INDICATE_CONNECT: u32 = 0xffff_000e;
const MSG_PEER_INFO: u32 = 0xffff_0010;
const MSG_RECEIVE: u32 = 0xffff_0011;
const MSG_SEND_COMPLETE: u32 = 0xffff_0014;
const MSG_TERMINATE_SESSION: u32 = 0xffff_0016;

/// {EBFE7BA0-628D-11D2-AE0F-006097B01411}
const SP_TCPIP: [u8; 16] = [
    0xa0, 0x7b, 0xfe, 0xeb, 0x8d, 0x62, 0xd2, 0x11, 0xae, 0x0f, 0x00, 0x60, 0x97, 0xb0, 0x14, 0x11,
];

// Address component types.
const WSTRING: u32 = 1;
const DWORD: u32 = 2;
const GUID: u32 = 3;
const BINARY: u32 = 4;
const ASTRING: u32 = 5;

const ADDRESSES: usize = 512;
const COMPONENTS: usize = 8;

/// A component of an address. Strings are kept as UTF-8, whatever they came as.
#[derive(Clone)]
struct Component {
    name: String,
    kind: u32,
    value: Vec<u8>,
}

#[derive(Clone)]
struct Address {
    guest: u32,
    refs: u32,
    components: Vec<Component>,
    user: Vec<u8>,
}

enum Payload {
    None,
    Data(Vec<u8>),
    Session(Box<Session>),
}

/// A message for the game's handler.
struct Message {
    kind: u32,
    /// Player id or operation handle, context, result.
    a: u32,
    b: u32,
    result: u32,
    payload: Payload,
}

/// An `EnumHosts` in progress.
struct Enumeration {
    handle: u32,
    context: u32,
    retry: Duration,
    end: Option<Instant>,
    next: Instant,
    app: [u8; 16],
    reported: Vec<[u8; 16]>,
}

#[derive(Default)]
struct Peer {
    net: Net,
    addresses: Vec<Option<Address>>,
    refs: u32,
    /// `Initialize`'s handler and its context.
    handler: u32,
    user: u32,
    queue: VecDeque<Message>,
    delivering: bool,
    next_handle: u32,
    /// `SetPeerInfo` before the session, and the local player.
    name: Vec<u8>,
    info: Vec<u8>,
    local: u32,
    enumeration: Option<Enumeration>,
    sent: u32,
    received: u32,
}

static PEER_STATE: Mutex<Option<Peer>> = Mutex::new(None);

struct State(MutexGuard<'static, Option<Peer>>);

impl std::ops::Deref for State {
    type Target = Peer;
    fn deref(&self) -> &Peer {
        self.0.as_ref().expect("made by peer()")
    }
}

impl std::ops::DerefMut for State {
    fn deref_mut(&mut self) -> &mut Peer {
        self.0.as_mut().expect("made by peer()")
    }
}

/// The state; never held while the game's handler runs.
fn peer() -> State {
    let mut g = lock(&PEER_STATE);
    g.get_or_insert_with(Peer::default);
    State(g)
}

/// A wide guest string as UTF-8 (at most `cap` bytes).
fn utf8(w: u32, cap: usize) -> Vec<u8> {
    let mut out = String::new();
    if w != 0 {
        let units = (0..).map(|i| ld16(w + 2 * i)).take_while(|&c| c != 0);
        for c in char::decode_utf16(units) {
            let c = c.unwrap_or('_');
            if out.len() + c.len_utf8() >= cap {
                break;
            }
            out.push(c);
        }
    }
    out.into_bytes()
}

/// UTF-8 to UTF-16 into the guest at `w` (room for `cap` characters, 0 `w`: just count); the
/// characters with the terminator.
fn to_wide(s: &[u8], w: u32, cap: u32) -> u32 {
    let text = String::from_utf8_lossy(s);
    let units: Vec<u16> = text.encode_utf16().collect();
    if w != 0 && cap != 0 {
        let n = units.len().min(cap as usize - 1);
        for (i, u) in units[..n].iter().enumerate() {
            st16(w + 2 * i as u32, *u);
        }
        st16(w + 2 * n as u32, 0);
    }
    units.len() as u32 + 1
}

fn put(p: u32, data: &[u8]) {
    bytes(p, data.len()).copy_from_slice(data);
}

fn guid(p: u32) -> [u8; 16] {
    let mut g = [0; 16];
    g.copy_from_slice(bytes(p, 16));
    g
}

fn guid_text(g: &[u8]) -> String {
    let w = |i: usize| u16::from_le_bytes([g[i], g[i + 1]]);
    let d1 = u32::from(w(0)) | u32::from(w(2)) << 16;
    let tail: String = g[10..16].iter().map(|b| format!("{b:02X}")).collect();
    format!(
        "{d1:08X}-{:04X}-{:04X}-{:02X}{:02X}-{tail}",
        w(4),
        w(6),
        g[8],
        g[9]
    )
}

impl Address {
    fn find(&self, name: &str) -> Option<&Component> {
        self.components.iter().find(|c| c.name == name)
    }

    fn set(&mut self, name: &str, kind: u32, value: &[u8]) {
        if value.len() > 128 {
            return;
        }
        let new = Component {
            name: name.to_string(),
            kind,
            value: value.to_vec(),
        };
        let count = self.components.len();
        match self.components.iter_mut().find(|c| c.name == name) {
            Some(c) => *c = new,
            None if count < COMPONENTS => self.components.push(new),
            None => {}
        }
    }

    /// A string component.
    fn text(&self, name: &str) -> Option<String> {
        let c = self
            .find(name)
            .filter(|c| c.kind == WSTRING || c.kind == ASTRING)?;
        let n = c
            .value
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(c.value.len());
        Some(String::from_utf8_lossy(&c.value[..n]).into_owned())
    }

    fn set_text(&mut self, name: &str, text: &[u8]) {
        let value = [text, b"\0"].concat();
        self.set(name, WSTRING, &value);
    }

    fn url(&self) -> String {
        let parts: Vec<String> = self
            .components
            .iter()
            .filter_map(|c| {
                let value = match c.kind {
                    DWORD => u32::from_le_bytes(c.value.get(..4)?.try_into().ok()?).to_string(),
                    GUID if c.value.len() >= 16 => format!("%7B{}%7D", guid_text(&c.value)),
                    WSTRING | ASTRING => self.text(&c.name)?,
                    _ => return None,
                };
                Some(format!("{}={value}", c.name))
            })
            .collect();
        format!("x-directplay:/{}", parts.join(";"))
    }

    fn build_from_url(&mut self, url: &[u8]) {
        self.components.clear();
        let url = url
            .windows(2)
            .position(|w| w == b":/")
            .map_or(url, |i| &url[i + 2..]);
        for part in url.split(|&b| b == b';') {
            let mut kv = part.splitn(2, |&b| b == b'=');
            let key = String::from_utf8_lossy(kv.next().unwrap_or_default()).into_owned();
            let raw = kv.next().unwrap_or_default();
            if key.is_empty() {
                continue;
            }
            let mut value = Vec::new();
            let mut i = 0;
            while i < raw.len() {
                let hex = (raw[i] == b'%')
                    .then(|| raw.get(i + 1..i + 3))
                    .flatten()
                    .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
                match hex {
                    Some(b) => {
                        value.push(b);
                        i += 3;
                    }
                    None => {
                        value.push(raw[i]);
                        i += 1;
                    }
                }
            }
            match key.as_str() {
                "port" => {
                    let v: u32 = std::str::from_utf8(&value)
                        .ok()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                    self.set(&key, DWORD, &v.to_le_bytes());
                }
                // The only provider there is.
                "provider" | "device" => self.set(&key, GUID, &SP_TCPIP),
                _ => self.set_text(&key, &value),
            }
        }
    }
}

fn address_vtable() -> u32 {
    static TABLE: OnceLock<u32> = OnceLock::new();
    *TABLE.get_or_init(|| {
        com_vtable(
            ADDRESS,
            "IDirectPlay8Address",
            &[
                "QueryInterface",
                "AddRef",
                "Release",
                "BuildFromURLW",
                "BuildFromURLA",
                "Duplicate",
                "SetEqual",
                "IsEqual",
                "Clear",
                "GetURLW",
                "GetURLA",
                "GetSP",
                "GetUserData",
                "SetSP",
                "SetUserData",
                "GetNumComponents",
                "GetComponentByName",
                "GetComponentByIndex",
                "AddComponent",
                "GetDevice",
                "SetDevice",
                "BuildFromDPADDRESS",
            ],
        )
    })
}

impl Peer {
    fn new_address(&mut self) -> Option<u32> {
        let table = address_vtable();
        let i = match self.addresses.iter().position(Option::is_none) {
            Some(i) => i,
            None if self.addresses.len() < ADDRESSES => {
                self.addresses.push(None);
                self.addresses.len() - 1
            }
            None => {
                eprintln!("[dpnet] out of address objects");
                return None;
            }
        };
        let guest = vm::heap_alloc(0, 8, true);
        st32(guest, table);
        st32(guest + 4, i as u32);
        self.addresses[i] = Some(Address {
            guest,
            refs: 1,
            components: Vec::new(),
            user: Vec::new(),
        });
        Some(guest)
    }

    fn address(&mut self, guest: u32) -> Option<&mut Address> {
        let i = if guest != 0 {
            ld32(guest + 4) as usize
        } else {
            return None;
        };
        self.addresses
            .get_mut(i)?
            .as_mut()
            .filter(|a| a.guest == guest)
    }

    /// An address for a host found or a player: provider, hostname, port.
    fn address_for(&mut self, ip: &str, port: u16) -> u32 {
        let Some(guest) = self.new_address() else {
            return 0;
        };
        if let Some(a) = self.address(guest) {
            a.set("provider", GUID, &SP_TCPIP);
            a.set_text("hostname", ip.as_bytes());
            a.set("port", DWORD, &u32::from(port).to_le_bytes());
        }
        guest
    }

    /// The references left.
    fn release_address(&mut self, guest: u32) -> u32 {
        let Some(a) = self.address(guest) else {
            return 0;
        };
        a.refs = a.refs.saturating_sub(1);
        let left = a.refs;
        if left == 0 {
            let i = ld32(guest + 4) as usize;
            self.addresses[i] = None;
            vm::heap_free(guest);
        }
        left
    }

    fn post(&mut self, kind: u32, a: u32, b: u32, result: u32, payload: Payload) {
        self.queue.push_back(Message {
            kind,
            a,
            b,
            result,
            payload,
        });
    }

    fn post_simple(&mut self, kind: u32, a: u32, b: u32, result: u32) {
        self.post(kind, a, b, result, Payload::None);
    }

    fn new_handle(&mut self) -> u32 {
        self.next_handle += 1;
        self.next_handle | 0x4000
    }

    /// What arrived on the network becomes messages for the handler.
    fn take(&mut self) {
        for e in self.net.take_events() {
            match e {
                Event::PlayerNew(p, existing) => {
                    if self.net.host && !existing {
                        let connect = peer_data(&p.data).1.to_vec();
                        self.post(MSG_INDICATE_CONNECT, p.id, 0, 0, Payload::Data(connect));
                    }
                    self.post_simple(MSG_CREATE_PLAYER, p.id, 0, 0);
                }
                Event::PlayerGone(p) => {
                    if p.local {
                        self.post_simple(MSG_TERMINATE_SESSION, 0, 0, ERR_HOSTTERMINATEDSESSION);
                    }
                    // HOSTDESTROYEDPLAYER, CONNECTIONLOST
                    self.post_simple(
                        MSG_DESTROY_PLAYER,
                        p.id,
                        p.context,
                        if p.local { 4 } else { 2 },
                    );
                }
                Event::PlayerData(p) => self.post_simple(MSG_PEER_INFO, p.id, 0, 0),
                Event::Receive { from, data, .. } => {
                    self.received += 1;
                    self.post(MSG_RECEIVE, from, 0, 0, Payload::Data(data));
                }
                Event::SessionLost => {
                    self.post_simple(MSG_TERMINATE_SESSION, 0, 0, ERR_CONNECTIONLOST);
                    self.destroy_all(3); // SESSIONTERMINATED
                }
                Event::SessionChanged => self.post_simple(MSG_APPLICATION_DESC, 0, 0, 0),
            }
        }
    }

    fn destroy_all(&mut self, reason: u32) {
        let players: Vec<(u32, u32)> = self.net.players().map(|p| (p.id, p.context)).collect();
        for (id, context) in players {
            self.post_simple(MSG_DESTROY_PLAYER, id, context, reason);
        }
    }

    fn cancel_enumeration(&mut self) {
        if let Some(e) = self.enumeration.take() {
            self.post_simple(MSG_ASYNC_OP_COMPLETE, e.handle, e.context, ERR_USERCANCEL);
            self.net.enum_stop();
        }
    }

    /// Ask again every retry interval, report what answers, end at the time asked for.
    fn enum_step(&mut self) {
        let Some(mut e) = self.enumeration.take() else {
            return;
        };
        let now = Instant::now();
        self.net.enum_poll();
        for s in self.net.sessions() {
            if e.reported.contains(&s.instance) || (e.app != [0; 16] && e.app != s.app) {
                continue;
            }
            e.reported.push(s.instance);
            self.post(
                MSG_ENUM_HOSTS_RESPONSE,
                0,
                e.context,
                0,
                Payload::Session(Box::new(s)),
            );
        }
        if e.end.is_some_and(|end| now >= end) {
            self.post_simple(MSG_ASYNC_OP_COMPLETE, e.handle, e.context, DPN_OK);
            self.net.enum_stop();
            return;
        }
        if now >= e.next {
            e.reported.clear(); // answers of the new round are reported again
            self.net.enum_start(None, true);
            e.next = now + e.retry;
        }
        self.enumeration = Some(e);
    }

    /// The network data of the local player: peer info and connect data.
    fn local_data(&self, connect: &[u8]) -> Vec<u8> {
        [
            &(self.info.len() as u32).to_le_bytes()[..],
            &self.info,
            connect,
        ]
        .concat()
    }

    fn create_local(&mut self, connect: &[u8], flags: u32, context: u32) {
        let player = Player {
            short_name: self.name.clone(),
            long_name: self.name.clone(),
            data: self.local_data(connect),
            flags,
            context,
            ..Player::default()
        };
        self.local = self.net.create_player(player);
        self.take();
    }

    fn close_session(&mut self) {
        self.net.close();
        self.net.take_events();
        self.local = 0;
    }
}

/// A player's peer info data and connect data (its network data: u32 size, info, connect).
fn peer_data(data: &[u8]) -> (&[u8], &[u8]) {
    let Some((head, rest)) = data.split_first_chunk::<4>() else {
        return (&[], &[]);
    };
    let n = u32::from_le_bytes(*head) as usize;
    rest.split_at_checked(n).unwrap_or((&[], rest))
}

/// DPN_APPLICATION_DESC (72 bytes) with the name and application data after it; its size.
fn desc_size(s: &Session) -> u32 {
    72 + 2 * to_wide(&s.name, 0, 0) + s.app_data.len() as u32
}

fn put_app_desc(p: u32, s: &Session) {
    bytes(p, 72).fill(0);
    st32(p, 72);
    st32(p + 4, s.flags);
    put(p + 8, &s.instance);
    put(p + 24, &s.app);
    st32(p + 40, s.max_players);
    st32(p + 44, s.cur_players);
    let name = p + 72;
    let length = to_wide(&s.name, 0, 0);
    to_wide(&s.name, name, length);
    st32(p + 48, name);
    if !s.app_data.is_empty() {
        put(name + 2 * length, &s.app_data);
        st32(p + 64, name + 2 * length);
        st32(p + 68, s.app_data.len() as u32);
    }
}

fn get_app_desc(p: u32) -> Session {
    let mut size = ld32(p + 68) as usize;
    let data = ld32(p + 64);
    if size > APPDATA {
        eprintln!("[dpnet] application data of {size} bytes cut to {APPDATA}");
        size = APPDATA;
    }
    Session {
        flags: ld32(p + 4),
        instance: guid(p + 8),
        app: guid(p + 24),
        max_players: ld32(p + 40),
        name: net::name(&utf8(ld32(p + 48), net::NAME)),
        app_data: if data != 0 {
            bytes(data, size).to_vec()
        } else {
            Vec::new()
        },
        ..Session::default()
    }
}

/// Hand one message to the game's handler.
unsafe fn deliver_one(cpu: *mut Cpu, m: Message) {
    let data: &[u8] = match &m.payload {
        Payload::Data(d) => d,
        _ => &[],
    };
    let msg = vm::heap_alloc(0, 64 + data.len() as u32 + 1024, true);
    let mut buffer = 0;
    let (handler, user) = {
        let mut s = peer();
        let context = s.net.player(m.a).map(|p| p.context);
        match m.kind {
            // size, id, context (the game may set it)
            MSG_CREATE_PLAYER => {
                st32(msg, 12);
                st32(msg + 4, m.a);
                st32(msg + 8, context.unwrap_or(m.b));
            }
            // size, id, context, reason
            MSG_DESTROY_PLAYER => {
                for (i, v) in [16, m.a, m.b, m.result].into_iter().enumerate() {
                    st32(msg + 4 * i as u32, v);
                }
            }
            // size, connect data, size, reply, size, reply context, player context, addresses
            MSG_INDICATE_CONNECT => {
                let connect = msg + 64;
                put(connect, data);
                let ip = s.net.player_ip(m.a);
                st32(msg, 36);
                st32(msg + 4, if data.is_empty() { 0 } else { connect });
                st32(msg + 8, data.len() as u32);
                let theirs = s.address_for(&ip, 0);
                let ours = s.address_for("0.0.0.0", 0);
                st32(msg + 28, theirs);
                st32(msg + 32, ours);
            }
            // size, sender, its context, data, size, buffer handle, flags
            MSG_RECEIVE => {
                buffer = vm::heap_alloc(0, (data.len() as u32).max(1), false);
                put(buffer, data);
                let fields = [
                    24,
                    m.a,
                    context.unwrap_or(0),
                    buffer,
                    data.len() as u32,
                    buffer,
                ];
                for (i, v) in fields.into_iter().enumerate() {
                    st32(msg + 4 * i as u32, v);
                }
            }
            MSG_PEER_INFO => {
                st32(msg, 12);
                st32(msg + 4, m.a);
                st32(msg + 8, context.unwrap_or(0));
            }
            // size, handle, context, result (send: + time)
            MSG_ASYNC_OP_COMPLETE | MSG_SEND_COMPLETE | MSG_CONNECT_COMPLETE => {
                let size = match m.kind {
                    MSG_SEND_COMPLETE => 20,
                    MSG_CONNECT_COMPLETE => 24, // + reply data, size
                    _ => 16,
                };
                for (i, v) in [size, m.a, m.b, m.result].into_iter().enumerate() {
                    st32(msg + 4 * i as u32, v);
                }
            }
            // size, sender, device, application desc, response, size, context, latency
            MSG_ENUM_HOSTS_RESPONSE => {
                if let Payload::Session(session) = &m.payload {
                    let (ip, port) = s
                        .net
                        .session_host(&session.instance)
                        .unwrap_or_else(|| ("127.0.0.1".to_string(), 0));
                    let desc = msg + 64;
                    put_app_desc(desc, session);
                    let sender = s.address_for(&ip, port);
                    if let Some(a) = s.address(sender) {
                        a.set("rc-instance", BINARY, &session.instance);
                    }
                    let device = s.address_for("0.0.0.0", 0);
                    st32(msg, 32);
                    st32(msg + 4, sender);
                    st32(msg + 8, device);
                    st32(msg + 12, desc);
                    st32(msg + 24, m.b);
                    st32(msg + 28, 10);
                }
            }
            MSG_APPLICATION_DESC => st32(msg, 4),
            // size, result, data, size
            MSG_TERMINATE_SESSION => {
                st32(msg, 16);
                st32(msg + 4, m.result);
            }
            _ => {}
        }
        (s.handler, s.user)
    };
    let result = imports::call_guest(cpu, handler, &[user, m.kind, msg]);
    // What the handler gave back.
    let mut s = peer();
    match m.kind {
        MSG_CREATE_PLAYER | MSG_INDICATE_CONNECT => {
            let at = if m.kind == MSG_CREATE_PLAYER { 8 } else { 24 };
            if let Some(p) = s.net.player_mut(m.a) {
                p.context = ld32(msg + at);
                if m.kind == MSG_INDICATE_CONNECT && result != DPN_OK {
                    eprintln!(
                        "[dpnet] the game turned down player {:#x} ({result:#010x}); it stays in the session",
                        m.a
                    );
                }
            }
        }
        // Else the game returns it with ReturnBuffer.
        MSG_RECEIVE if result != SUCCESS_PENDING => vm::heap_free(buffer),
        _ => {}
    }
    if m.kind == MSG_ENUM_HOSTS_RESPONSE || m.kind == MSG_INDICATE_CONNECT {
        let fields: &[u32] = if m.kind == MSG_INDICATE_CONNECT {
            &[28, 32]
        } else {
            &[4, 8]
        };
        for &at in fields {
            let a = ld32(msg + at);
            s.release_address(a);
        }
    }
    vm::heap_free(msg);
}

/// Hand the queued messages to the handler, unless it is running.
unsafe fn deliver(cpu: *mut Cpu) {
    {
        let mut s = peer();
        if s.delivering || s.handler == 0 {
            return;
        }
        s.delivering = true;
    }
    loop {
        let m = peer().queue.pop_front();
        let Some(m) = m else {
            break;
        };
        deliver_one(cpu, m);
    }
    peer().delivering = false;
}

/// At every message pump: the network, the enumeration, the messages for the game.
unsafe extern "C" fn pump(cpu: *mut Cpu) {
    {
        let mut s = peer();
        if s.handler == 0 {
            return;
        }
        if s.net.open {
            s.net.poll();
            s.take();
        }
        s.enum_step();
    }
    deliver(cpu);
}

unsafe extern "C" fn create_peer(_cpu: *mut Cpu, _iid: u32) -> u32 {
    static OBJECT: OnceLock<u32> = OnceLock::new();
    peer().refs += 1;
    *OBJECT.get_or_init(|| {
        let p = vm::heap_alloc(0, 8, true);
        let table = com_vtable(
            PEER,
            "IDirectPlay8Peer",
            &[
                "QueryInterface",
                "AddRef",
                "Release",
                "Initialize",
                "EnumServiceProviders",
                "CancelAsyncOperation",
                "Connect",
                "SendTo",
                "GetSendQueueInfo",
                "Host",
                "GetApplicationDesc",
                "SetApplicationDesc",
                "CreateGroup",
                "DestroyGroup",
                "AddPlayerToGroup",
                "RemovePlayerFromGroup",
                "SetGroupInfo",
                "GetGroupInfo",
                "EnumPlayersAndGroups",
                "EnumGroupMembers",
                "SetPeerInfo",
                "GetPeerInfo",
                "GetPeerAddress",
                "GetLocalHostAddresses",
                "Close",
                "EnumHosts",
                "DestroyPeer",
                "ReturnBuffer",
                "GetPlayerContext",
                "GetGroupContext",
                "GetCaps",
                "SetCaps",
                "SetSPCaps",
                "GetSPCaps",
                "GetConnectionInfo",
                "RegisterLobby",
                "TerminateSession",
            ],
        );
        st32(p, table);
        p
    })
}

unsafe extern "C" fn create_address(_cpu: *mut Cpu, _iid: u32) -> u32 {
    peer().new_address().unwrap_or(0)
}

/// Copy a value out with its size, as the `GetCurrentX(buffer, size*)` functions do.
fn answer_text(text: &[u8], buffer: u32, size: u32) -> u32 {
    let need = to_wide(text, 0, 0);
    let capacity = ld32(size);
    st32(size, need);
    if buffer == 0 || capacity < need {
        return ERR_BUFFERTOOSMALL;
    }
    to_wide(text, buffer, capacity);
    DPN_OK
}

/// A component's value as the guest sees it: strings as UTF-16, the rest as stored.
fn put_value(k: &Component, buffer: u32, size: u32, kind: u32) -> u32 {
    let text = &k.value[..k
        .value
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(k.value.len())];
    let need = if k.kind == WSTRING {
        2 * to_wide(text, 0, 0)
    } else {
        k.value.len() as u32
    };
    let capacity = ld32(size);
    st32(size, need);
    if kind != 0 {
        st32(kind, k.kind);
    }
    if buffer == 0 || capacity < need {
        return ERR_BUFFERTOOSMALL;
    }
    if k.kind == WSTRING {
        to_wide(text, buffer, need / 2);
    } else {
        put(buffer, &k.value);
    }
    DPN_OK
}

stdcall! {
    // ---- IDirectPlay8Address ----
    fn a_query_interface(c, this, _iid, out) {
        if let Some(a) = peer().address(this) {
            a.refs += 1;
        }
        st32(out, this);
        DPN_OK
    }
    fn a_add_ref(c, this) {
        peer().address(this).map_or(0, |a| {
            a.refs += 1;
            a.refs
        })
    }
    fn a_release(c, this) { peer().release_address(this) }
    fn a_build_from_url_w(c, this, url) {
        let url = utf8(url, 256);
        match peer().address(this) {
            Some(a) => {
                a.build_from_url(&url);
                DPN_OK
            }
            None => ERR_INVALIDPARAM,
        }
    }
    fn a_build_from_url_a(c, this, url) {
        match peer().address(this) {
            Some(a) => {
                a.build_from_url(cstr(url).unwrap_or_default());
                DPN_OK
            }
            None => ERR_INVALIDPARAM,
        }
    }
    fn a_duplicate(c, this, out) {
        let mut s = peer();
        let Some(source) = s.address(this).map(|a| a.clone()) else {
            return ERR_GENERIC;
        };
        let Some(guest) = s.new_address() else {
            return ERR_GENERIC;
        };
        if let Some(a) = s.address(guest) {
            (a.components, a.user) = (source.components, source.user);
        }
        st32(out, guest);
        DPN_OK
    }
    fn a_set_equal(c, this, other) {
        let mut s = peer();
        let Some(source) = s.address(other).map(|a| a.clone()) else {
            return ERR_INVALIDPARAM;
        };
        match s.address(this) {
            Some(a) => {
                (a.components, a.user) = (source.components, source.user);
                DPN_OK
            }
            None => ERR_INVALIDPARAM,
        }
    }
    fn a_is_equal(c, this, other) {
        let mut s = peer();
        let a = s.address(this).map(|a| a.url());
        let b = s.address(other).map(|a| a.url());
        match (a, b) {
            (Some(a), Some(b)) if a == b => SUCCESS_EQUAL,
            (Some(_), Some(_)) => SUCCESS_NOTEQUAL,
            _ => ERR_INVALIDPARAM,
        }
    }
    fn a_clear(c, this) {
        if let Some(a) = peer().address(this) {
            a.components.clear();
            a.user.clear();
        }
        DPN_OK
    }
    fn a_get_url_w(c, this, buffer, size) {
        match peer().address(this) {
            Some(a) => answer_text(a.url().as_bytes(), buffer, size),
            None => ERR_INVALIDPARAM,
        }
    }
    fn a_get_url_a(c, this, buffer, size) {
        let Some(url) = peer().address(this).map(|a| a.url()) else {
            return ERR_INVALIDPARAM;
        };
        let (need, capacity) = (url.len() as u32 + 1, ld32(size));
        st32(size, need);
        if buffer == 0 || capacity < need {
            return ERR_BUFFERTOOSMALL;
        }
        put_str(buffer, need, url.as_bytes());
        DPN_OK
    }
    fn a_get_sp(c, _this, out) {
        put(out, &SP_TCPIP);
        DPN_OK
    }
    fn a_set_sp(c, this, _guid) {
        if let Some(a) = peer().address(this) {
            a.set("provider", GUID, &SP_TCPIP);
        }
        DPN_OK
    }
    fn a_set_device(c, this, _guid) {
        if let Some(a) = peer().address(this) {
            a.set("device", GUID, &SP_TCPIP);
        }
        DPN_OK
    }
    fn a_get_user_data(c, this, buffer, size) {
        let Some(user) = peer().address(this).map(|a| a.user.clone()) else {
            return ERR_INVALIDPARAM;
        };
        let capacity = ld32(size);
        st32(size, user.len() as u32);
        if !user.is_empty() && (buffer == 0 || (capacity as usize) < user.len()) {
            return ERR_BUFFERTOOSMALL;
        }
        if !user.is_empty() {
            put(buffer, &user);
        }
        DPN_OK
    }
    fn a_set_user_data(c, this, data, size) {
        match peer().address(this).filter(|_| size <= 64) {
            Some(a) => {
                a.user = if size != 0 { bytes(data, size as usize).to_vec() } else { Vec::new() };
                DPN_OK
            }
            None => ERR_INVALIDPARAM,
        }
    }
    fn a_get_num_components(c, this, out) {
        st32(out, peer().address(this).map_or(0, |a| a.components.len() as u32));
        DPN_OK
    }
    fn a_get_component_by_name(c, this, name, buffer, size, kind) {
        let name = String::from_utf8_lossy(&utf8(name, 32)).into_owned();
        match peer().address(this).and_then(|a| a.find(&name).cloned()) {
            Some(k) => put_value(&k, buffer, size, kind),
            None => ERR_DOESNOTEXIST,
        }
    }
    fn a_get_component_by_index(c, this, index, name, name_length, buffer, size, kind) {
        let k = peer()
            .address(this)
            .and_then(|a| a.components.get(index as usize).cloned());
        let Some(k) = k else {
            return ERR_DOESNOTEXIST;
        };
        let need = to_wide(k.name.as_bytes(), 0, 0);
        let capacity = ld32(name_length);
        st32(name_length, need);
        let result = put_value(&k, buffer, size, kind);
        if name == 0 || capacity < need {
            return ERR_BUFFERTOOSMALL;
        }
        to_wide(k.name.as_bytes(), name, capacity);
        result
    }
    fn a_add_component(c, this, name, data, size, kind) {
        let name = String::from_utf8_lossy(&utf8(name, 32)).into_owned();
        let mut s = peer();
        let Some(a) = s.address(this) else {
            return ERR_INVALIDPARAM;
        };
        if kind == WSTRING {
            a.set_text(&name, &utf8(data, 128));
        } else if kind == ASTRING {
            let text = bytes(data, size as usize);
            let n = text.iter().position(|&b| b == 0).unwrap_or(text.len()).min(127);
            a.set_text(&name, &text[..n]);
        } else if size <= 128 {
            a.set(&name, kind, bytes(data, size as usize));
        }
        DPN_OK
    }
    fn a_build_from_dpaddress(c, _this, _address, _size) { ERR_INVALIDPARAM }

    // ---- IDirectPlay8Peer ----
    fn query_interface(c, this, _iid, out) {
        peer().refs += 1;
        st32(out, this);
        DPN_OK
    }
    fn add_ref(c, _this) {
        let mut s = peer();
        s.refs += 1;
        s.refs
    }
    fn release(c, _this) {
        let mut s = peer();
        s.refs = s.refs.saturating_sub(1);
        s.refs
    }
    fn initialize(c, _this, context, handler, _flags) {
        let mut s = peer();
        (s.user, s.handler) = (context, handler);
        DPN_OK
    }
    // TCP/IP. DPN_SERVICE_PROVIDER_INFO is flags, guid, name*, reserved*, reserved.
    fn enum_service_providers(c, _this, _sp, _app, buffer, size, count, _flags) {
        let name = b"DirectPlay8 TCP/IP Service Provider";
        let length = to_wide(name, 0, 0);
        let (need, capacity) = (32 + 2 * length, ld32(size));
        st32(size, need);
        st32(count, 1);
        if buffer == 0 || capacity < need {
            return ERR_BUFFERTOOSMALL;
        }
        bytes(buffer, 32).fill(0);
        put(buffer + 4, &SP_TCPIP);
        to_wide(name, buffer + 32, length);
        st32(buffer + 20, buffer + 32);
        DPN_OK
    }
    // Enumerations end (handle 0: everything).
    fn cancel_async_operation(c, _this, handle, _flags) {
        let mut s = peer();
        if s.enumeration.as_ref().is_some_and(|e| handle == 0 || handle == e.handle) {
            s.cancel_enumeration();
        }
        DPN_OK
    }
    fn host(cpu, _this, desc, _devices, _count, _security, _credentials, context, _flags) {
        let session = get_app_desc(desc);
        {
            let mut s = peer();
            if !s.net.host(&session) {
                return ERR_GENERIC;
            }
            s.net.take_events();
            s.create_local(&[], PLAYER_HOST, context);
            let local = s.local;
            s.post_simple(MSG_CREATE_PLAYER, local, context, 0);
            if trace(c"dplay") {
                eprintln!(
                    "[dpnet] hosting \"{}\", player {local:#x}",
                    String::from_utf8_lossy(&session.name)
                );
            }
        }
        deliver(cpu);
        DPN_OK
    }
    fn connect(cpu, _this, desc, host_address, _device, _security, _credentials, data, size, context, async_context, handle, flags) {
        let mut s = peer();
        let mut instance = guid(desc + 8);
        let hidden = s
            .address(host_address)
            .and_then(|a| a.find("rc-instance").map(|c| c.value.clone()));
        if let Some(h) = hidden.filter(|h| instance == [0; 16] && h.len() == 16) {
            instance.copy_from_slice(&h);
        }
        if instance == [0; 16] {
            // Only a host name: ask it, take its session of this application.
            let ip = s.address(host_address).and_then(|a| a.text("hostname")).unwrap_or_default();
            s.net.enum_start(Some(&ip), true);
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(1500) {
                net::sleep(10);
                s.net.enum_poll();
            }
            s.net.enum_stop();
            let app = guid(desc + 24);
            if let Some(found) = s.net.sessions().iter().find(|x| x.app == app) {
                instance = found.instance;
            }
        }
        let mut result = DPN_OK;
        if !s.net.join(&instance) {
            result = ERR_NOCONNECTION;
        } else {
            s.take();
            let connect = if size != 0 { bytes(data, size as usize).to_vec() } else { Vec::new() };
            s.create_local(&connect, 0, context);
            if s.local == 0 {
                s.close_session();
                result = ERR_NOCONNECTION;
            } else {
                let local = s.local;
                s.post_simple(MSG_CREATE_PLAYER, local, context, 0);
            }
        }
        if trace(c"dplay") {
            eprintln!("[dpnet] connect: {result:#010x}, player {:#x}", s.local);
        }
        let h = s.new_handle();
        s.post_simple(MSG_CONNECT_COMPLETE, h, async_context, result);
        drop(s);
        if flags & OP_SYNC != 0 {
            deliver(cpu);
            return result;
        }
        if handle != 0 {
            st32(handle, h);
        }
        SUCCESS_PENDING
    }
    fn send_to(c, _this, to, buffers, count, _timeout, async_context, handle, flags) {
        let mut all = Vec::new();
        for i in 0..count {
            let (length, data) = (ld32(buffers + 8 * i), ld32(buffers + 8 * i + 4));
            all.extend_from_slice(bytes(data, length as usize));
        }
        let mut s = peer();
        s.sent += 1;
        if s.sent % 200 == 0 && trace(c"dplay") {
            eprintln!("[dpnet] {} messages sent, {} received", s.sent, s.received);
        }
        let local = s.local;
        s.net.send(local, to, &all);
        s.take();
        // Everyone (id 0) includes the sender.
        if to == 0 && flags & SEND_NOLOOPBACK == 0 {
            s.post(MSG_RECEIVE, local, 0, 0, Payload::Data(all));
        }
        if flags & OP_SYNC != 0 {
            return DPN_OK;
        }
        let h = s.new_handle();
        if flags & SEND_NOCOMPLETE == 0 {
            s.post_simple(MSG_SEND_COMPLETE, h, async_context, DPN_OK);
        }
        if handle != 0 {
            st32(handle, h);
        }
        SUCCESS_PENDING
    }
    // Sends leave at once.
    fn get_send_queue_info(c, _this, _id, messages, size, _flags) {
        for p in [messages, size] {
            if p != 0 {
                st32(p, 0);
            }
        }
        DPN_OK
    }
    fn get_application_desc(c, _this, buffer, size, _flags) {
        let session = peer().net.current();
        let (need, capacity) = (desc_size(&session), ld32(size));
        st32(size, need);
        if buffer == 0 || capacity < need {
            return ERR_BUFFERTOOSMALL;
        }
        put_app_desc(buffer, &session);
        DPN_OK
    }
    // The host's; clients are told (APPLICATION_DESC).
    fn set_application_desc(c, _this, desc, _flags) {
        let mut session = get_app_desc(desc);
        let mut s = peer();
        session.app = s.net.current().app;
        s.net.set_session(&session);
        s.post_simple(MSG_APPLICATION_DESC, 0, 0, 0);
        DPN_OK
    }
    // Players only (DPNENUM_PLAYERS).
    fn enum_players_and_groups(c, _this, ids, count, want) {
        let mut s = peer();
        s.net.poll();
        s.take();
        let players: Vec<u32> = if want & 1 != 0 {
            s.net.players().map(|p| p.id).collect()
        } else {
            Vec::new()
        };
        let capacity = ld32(count);
        st32(count, players.len() as u32);
        if players.len() > capacity as usize || (!players.is_empty() && ids == 0) {
            return ERR_BUFFERTOOSMALL;
        }
        for (i, id) in players.iter().enumerate() {
            st32(ids + 4 * i as u32, *id);
        }
        DPN_OK
    }
    // DPN_PLAYER_INFO: size, which (1 name, 2 data), name*, data*, size, player flags.
    fn set_peer_info(c, _this, info, async_context, handle, flags) {
        let which = ld32(info + 4);
        let mut s = peer();
        if which & 1 != 0 {
            s.name = net::name(&utf8(ld32(info + 8), net::NAME));
        }
        if which & 2 != 0 {
            let (data, size) = (ld32(info + 12), ld32(info + 16));
            s.info = if size != 0 && data != 0 { bytes(data, size as usize).to_vec() } else { Vec::new() };
        }
        let local = s.local;
        if let Some(me) = s.net.player(local) {
            let connect = peer_data(&me.data).1.to_vec();
            let data = s.local_data(&connect);
            let name = s.name.clone();
            s.net.set_player(local, Some((&name, &name)), Some(&data), false);
            s.post_simple(MSG_PEER_INFO, local, 0, 0);
        }
        if flags & OP_SYNC != 0 {
            return DPN_OK;
        }
        let h = s.new_handle();
        s.post_simple(MSG_ASYNC_OP_COMPLETE, h, async_context, DPN_OK);
        if handle != 0 {
            st32(handle, h);
        }
        SUCCESS_PENDING
    }
    fn get_peer_info(c, _this, id, buffer, size, _flags) {
        let s = peer();
        let Some(p) = s.net.player(id) else {
            return ERR_INVALIDPLAYER;
        };
        let info = peer_data(&p.data).0;
        let length = to_wide(&p.short_name, 0, 0);
        let (need, capacity) = (24 + 2 * length + info.len() as u32, ld32(size));
        st32(size, need);
        if buffer == 0 || capacity < need {
            return ERR_BUFFERTOOSMALL;
        }
        st32(buffer, 24);
        st32(buffer + 4, 3);
        to_wide(&p.short_name, buffer + 24, length);
        st32(buffer + 8, buffer + 24);
        let data_at = buffer + 24 + 2 * length;
        put(data_at, info);
        st32(buffer + 12, if info.is_empty() { 0 } else { data_at });
        st32(buffer + 16, info.len() as u32);
        let flags = if p.local { PLAYER_LOCAL } else { 0 } | (p.flags & PLAYER_HOST);
        st32(buffer + 20, flags);
        DPN_OK
    }
    fn get_peer_address(c, _this, id, out, _flags) {
        let mut s = peer();
        if s.net.player(id).is_none() {
            return ERR_INVALIDPLAYER;
        }
        let ip = s.net.player_ip(id);
        let a = s.address_for(&ip, 0);
        st32(out, a);
        DPN_OK
    }
    fn get_local_host_addresses(c, _this, list, count, _flags) {
        let capacity = ld32(count);
        st32(count, 1);
        if list == 0 || capacity < 1 {
            return ERR_BUFFERTOOSMALL;
        }
        let a = peer().address_for("127.0.0.1", 0);
        st32(list, a);
        DPN_OK
    }
    // Every player is destroyed for the game, then the session ends.
    fn close(cpu, _this, _flags) {
        {
            let mut s = peer();
            s.cancel_enumeration();
            if s.net.open {
                s.destroy_all(1); // NORMAL
            }
        }
        deliver(cpu);
        let mut s = peer();
        s.close_session();
        s.handler = 0;
        DPN_OK
    }
    fn enum_hosts(cpu, _this, desc, host_address, _device, _user_data, _size, count, retry, timeout, context, handle, flags) {
        let h = {
            let mut s = peer();
            let ip = s.address(host_address).and_then(|a| a.text("hostname")).unwrap_or_default();
            s.cancel_enumeration();
            let retry_every = Duration::from_millis(u64::from(if retry != 0 { retry } else { 1500 }));
            let now = Instant::now();
            let end = (count != u32::MAX).then(|| {
                let rounds = if count != 0 { count } else { 5 };
                let last = u64::from(if timeout != 0 { timeout } else { 1500 });
                now + retry_every * rounds.min(1000) + Duration::from_millis(last)
            });
            let h = s.new_handle();
            s.enumeration = Some(Enumeration {
                handle: h,
                context,
                retry: retry_every,
                end,
                next: now + retry_every,
                app: if desc != 0 { guid(desc + 24) } else { [0; 16] },
                reported: Vec::new(),
            });
            s.net.enum_start(Some(&ip), true);
            if trace(c"dplay") {
                eprintln!("[dpnet] EnumHosts at \"{ip}\", count {count}, retry {retry}, timeout {timeout}, flags {flags:#x}");
            }
            h
        };
        if flags & OP_SYNC != 0 {
            while peer().enumeration.is_some() {
                net::sleep(10);
                peer().enum_step();
            }
            deliver(cpu);
            return DPN_OK;
        }
        if handle != 0 {
            st32(handle, h);
        }
        SUCCESS_PENDING
    }
    // The host removes a player.
    fn destroy_peer(c, _this, id, _data, _size, _flags) {
        let mut s = peer();
        let Some(context) = s.net.player(id).filter(|_| s.net.host).map(|p| p.context) else {
            return ERR_INVALIDPLAYER;
        };
        s.post_simple(MSG_DESTROY_PLAYER, id, context, 4); // HOSTDESTROYEDPLAYER
        s.net.destroy_player(id);
        DPN_OK
    }
    // A received buffer the handler kept.
    fn return_buffer(c, _this, buffer, _flags) {
        if buffer != 0 {
            vm::heap_free(buffer);
        }
        DPN_OK
    }
    fn get_player_context(c, _this, id, out, _flags) {
        match peer().net.player(id) {
            Some(p) => {
                st32(out, p.context);
                DPN_OK
            }
            None => ERR_INVALIDPLAYER,
        }
    }
    // DPN_CAPS: size, flags, connect timeout, retries, keep-alive.
    fn get_caps(c, _this, caps, _flags) {
        for (at, v) in [(4, 0), (8, 200), (12, 14), (16, 60000)] {
            st32(caps + at, v);
        }
        DPN_OK
    }
    // DPN_SP_CAPS: size, flags, threads, enum count, retry, timeout, max enum payload, buffers
    // per thread, system buffer size.
    fn get_sp_caps(c, _this, _sp, caps, _flags) {
        for (i, v) in [0, 2, 5, 1500, 1500, 983, 1, 8192].into_iter().enumerate() {
            st32(caps + 4 + 4 * i as u32, v);
        }
        DPN_OK
    }
    // Latency 20 ms, the rest 0.
    fn get_connection_info(c, _this, _id, info, _flags) {
        let size = ld32(info);
        if size > 4 && size < 512 {
            bytes(info + 4, size as usize - 4).fill(0);
        }
        st32(info + 4, 20);
        st32(info + 8, 1_000_000);
        st32(info + 12, 1_000_000);
        DPN_OK
    }
    // The host ends it for everyone.
    fn terminate_session(cpu, _this, _data, _size, _flags) {
        {
            let mut s = peer();
            s.post_simple(MSG_TERMINATE_SESSION, 0, 0, ERR_HOSTTERMINATEDSESSION);
            s.destroy_all(3); // SESSIONTERMINATED
        }
        deliver(cpu);
        peer().close_session();
        DPN_OK
    }
    fn ok3(c, _this, _a, _b) { DPN_OK }
    fn ok4(c, _this, _a, _b, _d) { DPN_OK }
}

pub fn register_all() {
    let define = |dll: &str, interface: &str, methods: &[(&str, GuestFn)]| {
        for &(method, f) in methods {
            register(dll, &[(&format!("{interface}::{method}"), f)]);
        }
    };
    define(
        PEER,
        "IDirectPlay8Peer",
        &[
            ("QueryInterface", query_interface),
            ("AddRef", add_ref),
            ("Release", release),
            ("Initialize", initialize),
            ("EnumServiceProviders", enum_service_providers),
            ("CancelAsyncOperation", cancel_async_operation),
            ("Connect", connect),
            ("SendTo", send_to),
            ("GetSendQueueInfo", get_send_queue_info),
            ("Host", host),
            ("GetApplicationDesc", get_application_desc),
            ("SetApplicationDesc", set_application_desc),
            ("EnumPlayersAndGroups", enum_players_and_groups),
            ("SetPeerInfo", set_peer_info),
            ("GetPeerInfo", get_peer_info),
            ("GetPeerAddress", get_peer_address),
            ("GetLocalHostAddresses", get_local_host_addresses),
            ("Close", close),
            ("EnumHosts", enum_hosts),
            ("DestroyPeer", destroy_peer),
            ("ReturnBuffer", return_buffer),
            ("GetPlayerContext", get_player_context),
            ("GetCaps", get_caps),
            ("SetCaps", ok3),
            ("GetSPCaps", get_sp_caps),
            ("SetSPCaps", ok4),
            ("GetConnectionInfo", get_connection_info),
            ("RegisterLobby", ok4),
            ("TerminateSession", terminate_session),
        ],
    );
    define(
        ADDRESS,
        "IDirectPlay8Address",
        &[
            ("QueryInterface", a_query_interface),
            ("AddRef", a_add_ref),
            ("Release", a_release),
            ("BuildFromURLW", a_build_from_url_w),
            ("BuildFromURLA", a_build_from_url_a),
            ("Duplicate", a_duplicate),
            ("SetEqual", a_set_equal),
            ("IsEqual", a_is_equal),
            ("Clear", a_clear),
            ("GetURLW", a_get_url_w),
            ("GetURLA", a_get_url_a),
            ("GetSP", a_get_sp),
            ("GetUserData", a_get_user_data),
            ("SetSP", a_set_sp),
            ("SetUserData", a_set_user_data),
            ("GetNumComponents", a_get_num_components),
            ("GetComponentByName", a_get_component_by_name),
            ("GetComponentByIndex", a_get_component_by_index),
            ("AddComponent", a_add_component),
            ("GetDevice", a_get_sp),
            ("SetDevice", a_set_device),
            ("BuildFromDPADDRESS", a_build_from_dpaddress),
        ],
    );
    register_class(c"{286F484D-375E-4458-A272-B138E2F80A6A}", create_peer);
    register_class(c"{934A9523-A3CA-4BC5-ADA0-D6D95D979421}", create_address);
    // SAFETY: a hook with the signature asked for.
    unsafe { c::rc_add_pump_hook(pump) };
}
