// SPDX-License-Identifier: MIT
//! DirectPlay 4 (dplayx, the ANSI interfaces) and the lobby's address functions, for Cultures
//! 1's lifted `DPlayDLL.dll`. One service provider is offered, TCP/IP. Messages wait in a queue
//! until the game receives them; arrivals, departures and data changes become DirectPlay's
//! system messages there. Delivery is guaranteed and in order. Groups are accepted but have no
//! members. What the wrapper depends on: RESEARCH, "DirectPlay".
//!
//! COM objects: one object answers for every `IDirectPlay` version.

use super::net::{self, Event, Net, Player, Session, NAME};
use crate::api::*;
use crate::c;
use rc_runtime::{imports, process};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};

const COM: &str = "DPLAY_COM";
const LOBBY: &str = "DPLAYLOBBY_COM";
const DP_OK: u32 = 0;
const DPERR_BUFFERTOOSMALL: u32 = 0x8877_001e;
const DPERR_INVALIDPLAYER: u32 = 0x8877_0096;
const DPERR_NOMESSAGES: u32 = 0x8877_00be;
const DPERR_NOSESSIONS: u32 = 0x8877_00dc;
const DPERR_CONNECTING: u32 = 0x8877_015e;
const DPERR_NOTLOBBIED: u32 = 0x8877_042e;
const DPERR_INVALIDPARAMS: u32 = 0x8007_0057;
const DPERR_GENERIC: u32 = 0x8000_4005;
const DPERR_UNSUPPORTED: u32 = 0x8000_4001;

const SYS_CREATE_PLAYER: u32 = 3;
const SYS_DESTROY_PLAYER: u32 = 5;
const SYS_SESSION_LOST: u32 = 0x31;
const SYS_SET_PLAYER_DATA: u32 = 0x102;
/// A system message's fixed part; the names and the player's data follow.
const SYS_HEAD: usize = 64;

const SP_TCPIP: [u8; 16] = [
    0xe0, 0x5e, 0xe9, 0x36, 0x77, 0x85, 0xcf, 0x11, 0x96, 0x0c, 0x00, 0x80, 0xc7, 0x53, 0x4e, 0x82,
];
const AID_SP: [u8; 16] = [
    0xc0, 0x16, 0xd9, 0x07, 0xaf, 0xe0, 0xcf, 0x11, 0x9c, 0x4e, 0x00, 0xa0, 0xc9, 0x05, 0x42, 0x5e,
];
const AID_INET: [u8; 16] = [
    0xa0, 0x4d, 0xa5, 0xc4, 0xaf, 0xe0, 0xcf, 0x11, 0x9c, 0x4e, 0x00, 0xa0, 0xc9, 0x05, 0x42, 0x5e,
];

struct Message {
    from: u32,
    to: u32,
    data: Vec<u8>,
}

struct Play {
    net: Net,
    queue: VecDeque<Message>,
    sent: u32,
    received: u32,
    /// The address the player typed (`DPAID_INet`).
    typed_host: String,
}

static PLAY: Mutex<Option<Play>> = Mutex::new(None);

struct State(MutexGuard<'static, Option<Play>>);

impl std::ops::Deref for State {
    type Target = Play;
    fn deref(&self) -> &Play {
        self.0.as_ref().expect("made by play()")
    }
}

impl std::ops::DerefMut for State {
    fn deref_mut(&mut self) -> &mut Play {
        self.0.as_mut().expect("made by play()")
    }
}

fn play() -> State {
    let mut g = lock(&PLAY);
    g.get_or_insert_with(|| Play {
        net: Net::default(),
        queue: VecDeque::new(),
        sent: 0,
        received: 0,
        typed_host: String::new(),
    });
    State(g)
}

impl Play {
    fn enqueue(&mut self, from: u32, to: u32, data: Vec<u8>) {
        self.queue.push_back(Message { from, to, data });
        // Each local player's event (CreatePlayer) is set when a message for it arrives.
        for p in self.net.players() {
            if p.local && p.context != 0 && (to == 0 || to == p.id) {
                // SAFETY: an event handle the game gave.
                unsafe { c::rc_k32_set_event(p.context) };
            }
        }
    }

    /// A system message about a player, to all local players. `Receive` points the message's
    /// pointers at the names and the data:
    /// CREATE (48 bytes): type, player type, id, current players, data*, size, DPNAME at 24,
    /// parent, flags; DESTROY (52 bytes): type, player type, id, local data*, size, remote
    /// data*, size, DPNAME at 28, ...; SETDATA (20 bytes): type, player type, id, data*, size.
    fn system(&mut self, kind: u32, p: &Player) {
        let mut m = vec![0u8; SYS_HEAD + 2 * NAME];
        for (i, w) in [kind, 1 /* DPPLAYERTYPE_PLAYER */, p.id]
            .into_iter()
            .enumerate()
        {
            m[4 * i..4 * i + 4].copy_from_slice(&w.to_le_bytes());
        }
        m[SYS_HEAD..SYS_HEAD + p.short_name.len()].copy_from_slice(&p.short_name);
        let long = SYS_HEAD + NAME;
        m[long..long + p.long_name.len()].copy_from_slice(&p.long_name);
        m.extend_from_slice(&p.data);
        self.enqueue(0, 0, m);
    }

    /// What arrived on the network becomes messages for the game.
    fn take(&mut self) {
        for e in self.net.take_events() {
            match e {
                Event::PlayerNew(p, false) => self.system(SYS_CREATE_PLAYER, &p),
                Event::PlayerGone(p) => self.system(SYS_DESTROY_PLAYER, &p),
                Event::PlayerData(p) => self.system(SYS_SET_PLAYER_DATA, &p),
                Event::Receive { from, to, data } => self.enqueue(from, to, data),
                Event::SessionLost => {
                    self.enqueue(0, 0, SYS_SESSION_LOST.to_le_bytes().to_vec());
                }
                Event::PlayerNew(..) | Event::SessionChanged => {}
            }
        }
    }

    fn poll(&mut self) {
        self.net.poll();
        self.take();
    }

    fn open(&mut self, desc: u32, flags: u32) -> u32 {
        self.queue.clear();
        self.net.take_events();
        let ok = if flags & 2 != 0 {
            // DPOPEN_CREATE
            let s = get_desc(desc);
            if self.net.host(&s) {
                DP_OK
            } else {
                DPERR_GENERIC
            }
        } else if self.net.join(&guid(desc + 8)) {
            DP_OK
        } else {
            DPERR_NOSESSIONS
        };
        self.take();
        ok
    }
}

fn guid(p: u32) -> [u8; 16] {
    let mut g = [0; 16];
    g.copy_from_slice(bytes(p, 16));
    g
}

fn put(p: u32, data: &[u8]) {
    bytes(p, data.len()).copy_from_slice(data);
}

/// DPSESSIONDESC2 (80 bytes) and the session name after it (callers leave 64 bytes).
fn put_desc(d: u32, s: &Session) {
    bytes(d, 80).fill(0);
    st32(d, 80);
    st32(d + 4, s.flags);
    put(d + 8, &s.instance);
    put(d + 24, &s.app);
    st32(d + 40, s.max_players);
    st32(d + 44, s.cur_players);
    let user = s.app_data.len().min(16);
    put(d + 64, &s.app_data[..user]); // dwUser1..4
    put_str(d + 80, NAME as u32, &s.name);
    st32(d + 48, d + 80);
}

fn get_desc(d: u32) -> Session {
    Session {
        flags: ld32(d + 4),
        app: guid(d + 24),
        max_players: ld32(d + 40),
        app_data: bytes(d + 64, 16).to_vec(),
        name: net::name(cstr(ld32(d + 48)).unwrap_or(b"Game")),
        ..Session::default()
    }
}

/// A DPNAME's short and long name.
fn names(dpname: u32) -> (Vec<u8>, Vec<u8>) {
    let get = |at| {
        if dpname == 0 {
            Vec::new()
        } else {
            net::name(cstr(ld32(dpname + at)).unwrap_or_default())
        }
    };
    (get(8), get(12))
}

/// A vtable and the object with it, made once.
fn object(cell: &OnceLock<u32>, com: &str, interface: &str, methods: &[&str]) -> u32 {
    *cell.get_or_init(|| {
        let p = vm::heap_alloc(0, 8, true);
        st32(p, com_vtable(com, interface, methods));
        p
    })
}

static REFS: AtomicU32 = AtomicU32::new(0);
static LOBBY_REFS: AtomicU32 = AtomicU32::new(0);

fn add(refs: &AtomicU32) -> u32 {
    refs.fetch_add(1, Relaxed) + 1
}

fn drop_ref(refs: &AtomicU32) -> u32 {
    let left = refs.load(Relaxed).saturating_sub(1);
    refs.store(left, Relaxed);
    left
}

unsafe extern "C" fn create(_cpu: *mut Cpu, _iid: u32) -> u32 {
    static OBJECT: OnceLock<u32> = OnceLock::new();
    add(&REFS);
    object(
        &OBJECT,
        COM,
        "IDirectPlay4A",
        &[
            "QueryInterface",
            "AddRef",
            "Release",
            "AddPlayerToGroup",
            "Close",
            "CreateGroup",
            "CreatePlayer",
            "DeletePlayerFromGroup",
            "DestroyGroup",
            "DestroyPlayer",
            "EnumGroupPlayers",
            "EnumGroups",
            "EnumPlayers",
            "EnumSessions",
            "GetCaps",
            "GetGroupData",
            "GetGroupName",
            "GetMessageCount",
            "GetPlayerAddress",
            "GetPlayerCaps",
            "GetPlayerData",
            "GetPlayerName",
            "GetSessionDesc",
            "Initialize",
            "Open",
            "Receive",
            "Send",
            "SetGroupData",
            "SetGroupName",
            "SetPlayerData",
            "SetPlayerName",
            "SetSessionDesc",
            "AddGroupToGroup",
            "CreateGroupInGroup",
            "DeleteGroupFromGroup",
            "EnumConnections",
            "EnumGroupsInGroup",
            "GetGroupConnectionSettings",
            "InitializeConnection",
            "SecureOpen",
            "SendChatMessage",
            "SetGroupConnectionSettings",
            "StartSession",
            "GetGroupFlags",
            "GetGroupParent",
            "GetPlayerAccount",
            "GetPlayerFlags",
            "GetGroupOwner",
            "SetGroupOwner",
            "SendEx",
            "GetMessageQueue",
            "CancelMessage",
            "CancelPriority",
        ],
    )
}

unsafe extern "C" fn create_lobby(_cpu: *mut Cpu, _iid: u32) -> u32 {
    static OBJECT: OnceLock<u32> = OnceLock::new();
    add(&LOBBY_REFS);
    object(
        &OBJECT,
        LOBBY,
        "IDirectPlayLobby3A",
        &[
            "QueryInterface",
            "AddRef",
            "Release",
            "Connect",
            "CreateAddress",
            "EnumAddress",
            "EnumAddressTypes",
            "EnumLocalApplications",
            "GetConnectionSettings",
            "ReceiveLobbyMessage",
            "RunApplication",
            "SendLobbyMessage",
            "SetConnectionSettings",
            "SetLobbyMessageEvent",
            "CreateCompoundAddress",
            "ConnectEx",
            "RegisterApplication",
            "UnregisterApplication",
            "WaitForConnectionSettings",
        ],
    )
}

fn send(from: u32, to: u32, data: u32, size: u32) {
    let mut p = play();
    p.sent += 1;
    if p.sent % 500 == 0 && trace(c"dplay") {
        eprintln!("[dplay] {} messages sent, {} received", p.sent, p.received);
    }
    p.net.send(from, to, bytes(data, size as usize));
    p.take();
}

/// Write address elements (guid, size, data) into the guest buffer if they fit.
fn put_address(out: u32, size: u32, elements: &[(Vec<u8>, Vec<u8>)]) -> u32 {
    let need: u32 = elements.iter().map(|e| 20 + e.1.len() as u32).sum();
    let capacity = ld32(size);
    st32(size, need);
    if out == 0 || capacity < need {
        return DPERR_BUFFERTOOSMALL;
    }
    let mut at = out;
    for (guid, data) in elements {
        put(at, guid);
        st32(at + 16, data.len() as u32);
        put(at + 20, data);
        at += 20 + data.len() as u32;
    }
    DP_OK
}

/// An element's GUID and data, copied out of the guest.
fn element(guid: u32, size: u32, data: u32) -> (Vec<u8>, Vec<u8>) {
    let d = if size != 0 {
        bytes(data, size as usize).to_vec()
    } else {
        Vec::new()
    };
    (bytes(guid, 16).to_vec(), d)
}

stdcall! {
    fn query_interface(c, this, _iid, out) {
        add(&REFS);
        st32(out, this);
        DP_OK
    }
    fn add_ref(c, _this) { add(&REFS) }
    fn release(c, _this) { drop_ref(&REFS) }
    // TCP/IP, as one DPADDRESS element: DPAID_ServiceProvider.
    fn enum_connections(cpu, _this, _app, callback, context, _flags) {
        static SP_NAME: OnceLock<u32> = OnceLock::new();
        let name_text = *SP_NAME
            .get_or_init(|| process::alloc_str(b"Internet TCP/IP Connection For DirectPlay"));
        let b = vm::heap_alloc(0, 16 + 36 + 16, true);
        let (guid_at, address, name) = (b, b + 16, b + 52);
        put(guid_at, &SP_TCPIP);
        put(address, &AID_SP);
        st32(address + 16, 16);
        put(address + 20, &SP_TCPIP);
        st32(name, 16);
        st32(name + 8, name_text);
        st32(name + 12, name_text);
        imports::call_guest(cpu, callback, &[guid_at, address, 36, name, 0, context]);
        vm::heap_free(b);
        DP_OK
    }
    // A DPADDRESS: a chain of (guid, size, data).
    fn initialize_connection(c, _this, connection, _flags) {
        let mut at = connection;
        let mut host = String::new();
        for _ in 0..16 {
            if at == 0 {
                break;
            }
            let length = ld32(at + 16);
            if length > 4096 {
                break;
            }
            let kind = guid(at);
            if kind == AID_INET && length != 0 {
                let d = bytes(at + 20, length.min(63) as usize);
                let d = &d[..d.iter().position(|&b| b == 0).unwrap_or(d.len())];
                host = String::from_utf8_lossy(d).into_owned();
                break;
            }
            if kind != AID_SP {
                break;
            }
            at += 20 + length;
        }
        play().typed_host = host;
        DP_OK
    }
    // Synchronous: ask, wait the timeout (at most 3 s), report. DPENUMSESSIONS_ASYNC (0x10):
    // report what is known and keep asking; with RETURNSTATUS (0x80) the first call answers
    // DPERR_CONNECTING while the first answers are on their way.
    fn enum_sessions(cpu, _this, desc, timeout, callback, context, flags) {
        let list = {
            let mut p = play();
            let typed = p.typed_host.clone();
            if flags & 0x10 != 0 {
                match p.net.enum_age() {
                    None => {
                        p.net.enum_start(Some(&typed), true);
                        if flags & 0x80 != 0 {
                            return DPERR_CONNECTING;
                        }
                    }
                    Some(age) if age.as_millis() > 1000 => p.net.enum_start(Some(&typed), false),
                    Some(_) => {}
                }
                p.net.enum_poll();
            } else {
                p.net.enum_start(Some(&typed), true);
                let wait = if timeout != 0 && timeout < 3000 { timeout } else { 1000 };
                let start = std::time::Instant::now();
                loop {
                    net::sleep(10);
                    p.net.enum_poll();
                    if start.elapsed().as_millis() >= u128::from(wait) {
                        break;
                    }
                }
                p.net.enum_stop();
            }
            p.net.sessions()
        };
        let app = guid(desc + 24);
        if trace(c"dplay") {
            eprintln!("[dplay] EnumSessions flags {flags:#x}: {} sessions", list.len());
        }
        let d = vm::heap_alloc(0, 80 + NAME as u32, true);
        let t = vm::heap_alloc(0, 4, true);
        for s in list.iter().filter(|s| app == [0; 16] || s.app == app) {
            put_desc(d, s);
            st32(t, timeout);
            if imports::call_guest(cpu, callback, &[d, t, 0, context]) == 0 {
                break;
            }
        }
        imports::call_guest(cpu, callback, &[0, t, 1 /* DPESC_TIMEDOUT */, context]);
        vm::heap_free(d);
        vm::heap_free(t);
        DP_OK
    }
    fn open(c, _this, desc, flags) { play().open(desc, flags) }
    // No security here.
    fn secure_open(c, _this, desc, flags, _security, _credentials) { play().open(desc, flags) }
    fn close(c, _this) {
        let mut p = play();
        p.net.enum_stop();
        p.net.close();
        p.net.take_events();
        p.queue.clear();
        DP_OK
    }
    fn create_player(c, _this, out, dpname, event, data, size, flags) {
        let (short_name, long_name) = names(dpname);
        let player = Player {
            short_name,
            long_name,
            data: if size != 0 && data != 0 { bytes(data, size as usize).to_vec() } else { Vec::new() },
            flags,
            context: event,
            ..Player::default()
        };
        let mut p = play();
        let id = p.net.create_player(player);
        p.take();
        if id == 0 {
            return DPERR_GENERIC;
        }
        if !p.queue.is_empty() && event != 0 {
            c::rc_k32_set_event(event);
        }
        st32(out, id);
        DP_OK
    }
    fn destroy_player(c, _this, id) {
        if play().net.destroy_player(id) { DP_OK } else { DPERR_INVALIDPLAYER }
    }
    // DPSET_LOCAL (1) keeps it on this machine.
    fn set_player_data(c, _this, id, data, size, flags) {
        let d = if size != 0 { bytes(data, size as usize).to_vec() } else { Vec::new() };
        if play().net.set_player(id, None, Some(&d), flags & 1 != 0) { DP_OK } else { DPERR_INVALIDPLAYER }
    }
    fn set_player_name(c, _this, id, dpname, flags) {
        let (s, l) = names(dpname);
        if play().net.set_player(id, Some((&s, &l)), None, flags & 1 != 0) {
            DP_OK
        } else {
            DPERR_INVALIDPLAYER
        }
    }
    fn get_player_data(c, _this, id, data, size, _flags) {
        let p = play();
        let Some(player) = p.net.player(id) else {
            return DPERR_INVALIDPLAYER;
        };
        let (capacity, n) = (ld32(size), player.data.len() as u32);
        st32(size, n);
        if n != 0 && (data == 0 || capacity < n) {
            return DPERR_BUFFERTOOSMALL;
        }
        if n != 0 {
            put(data, &player.data);
        }
        DP_OK
    }
    fn send_message(c, _this, from, to, _flags, data, size) {
        send(from, to, data, size);
        DP_OK
    }
    fn send_ex(c, _this, from, to, _flags, data, size, _priority, _timeout, _context, id) {
        send(from, to, data, size);
        if id != 0 {
            st32(id, 0);
        }
        DP_OK
    }
    fn receive(c, _this, from, to, flags, data, size) {
        let mut p = play();
        p.poll();
        let want = |m: &Message| {
            // DPRECEIVE_TOPLAYER, DPRECEIVE_FROMPLAYER
            !(flags & 2 != 0 && to != 0 && m.to != 0 && m.to != ld32(to))
                && !(flags & 4 != 0 && from != 0 && m.from != ld32(from))
        };
        let Some(i) = p.queue.iter().position(want) else {
            return DPERR_NOMESSAGES;
        };
        let count = p.net.player_count();
        let m = &p.queue[i];
        let (capacity, n) = (ld32(size), m.data.len() as u32);
        st32(size, n);
        if data == 0 || capacity < n {
            return DPERR_BUFFERTOOSMALL;
        }
        put(data, &m.data);
        if m.from == 0 && m.data.len() >= SYS_HEAD + 2 * NAME {
            // Point the system message at the names and the data that follow it.
            let name_at = data + SYS_HEAD as u32;
            let long_at = name_at + NAME as u32;
            let pdata = name_at + 2 * NAME as u32;
            let dsize = n - (SYS_HEAD + 2 * NAME) as u32;
            let pointer = if dsize != 0 { pdata } else { 0 };
            let fields: &[(u32, u32)] = match ld32(data) {
                SYS_CREATE_PLAYER => &[(12, count), (16, pointer), (20, dsize), (24, 16), (32, name_at), (36, long_at)],
                SYS_DESTROY_PLAYER => &[(20, pointer), (24, dsize), (28, 16), (36, name_at), (40, long_at)],
                SYS_SET_PLAYER_DATA => &[(12, pointer), (16, dsize)],
                _ => &[],
            };
            for &(at, v) in fields {
                st32(data + at, v);
            }
        }
        let (mfrom, mto) = (m.from, m.to);
        st32(from, mfrom);
        if to != 0 {
            st32(to, mto);
        }
        if flags & 8 == 0 {
            // not DPRECEIVE_PEEK
            p.queue.remove(i);
        }
        p.received += u32::from(mfrom != 0);
        DP_OK
    }
    fn get_message_count(c, _this, _id, count) {
        let mut p = play();
        p.poll();
        st32(count, p.queue.len() as u32);
        DP_OK
    }
    // DPMESSAGEQUEUE_SEND (1): sends leave at once, that queue is empty. RECEIVE (2): ours.
    fn get_message_queue(c, _this, _from, to, flags, messages, size) {
        let mut p = play();
        p.poll();
        let (mut n, mut total) = (0, 0);
        if flags & 2 != 0 {
            for m in p.queue.iter().filter(|m| to == 0 || m.to == 0 || m.to == to) {
                n += 1;
                total += m.data.len() as u32;
            }
        }
        if messages != 0 {
            st32(messages, n);
        }
        if size != 0 {
            st32(size, total);
        }
        DP_OK
    }
    // Filter: DPENUMPLAYERS_LOCAL (8) or _REMOTE (2) only; the callback's flags say which a
    // player is (DPlayDLL takes the local one as its own), plus server player and spectator.
    fn enum_players(cpu, _this, _guid, callback, context, want) {
        let players: Vec<Player> = {
            let mut p = play();
            p.poll();
            p.net
                .players()
                .filter(|p| !(want & 8 != 0 && !p.local || want & 2 != 0 && p.local))
                .cloned()
                .collect()
        };
        let name = vm::heap_alloc(0, 16 + 2 * NAME as u32, true);
        for p in players {
            bytes(name, 16 + 2 * NAME).fill(0);
            st32(name, 16);
            put(name + 16, &p.short_name);
            put(name + 16 + NAME as u32, &p.long_name);
            st32(name + 8, name + 16);
            st32(name + 12, name + 16 + NAME as u32);
            let flags = (p.flags & 0x300) | if p.local { 8 } else { 2 };
            if imports::call_guest(cpu, callback, &[p.id, 1, name, flags, context]) == 0 {
                break;
            }
        }
        vm::heap_free(name);
        DP_OK
    }
    // A DPNAME and its strings.
    fn get_player_name(c, _this, id, data, size) {
        let p = play();
        let Some(player) = p.net.player(id) else {
            return DPERR_INVALIDPLAYER;
        };
        let (ls, ll) = (player.short_name.len() as u32 + 1, player.long_name.len() as u32 + 1);
        let (need, capacity) = (16 + ls + ll, ld32(size));
        st32(size, need);
        if data == 0 || capacity < need {
            return DPERR_BUFFERTOOSMALL;
        }
        st32(data, 16);
        st32(data + 4, 0);
        put_str(data + 16, ls, &player.short_name);
        put_str(data + 16 + ls, ll, &player.long_name);
        st32(data + 8, data + 16);
        st32(data + 12, data + 16 + ls);
        DP_OK
    }
    // The service provider and the player's IP address.
    fn get_player_address(c, _this, id, data, size) {
        let p = play();
        if p.net.player(id).is_none() {
            return DPERR_INVALIDPLAYER;
        }
        let mut ip = p.net.player_ip(id).into_bytes();
        ip.push(0);
        let elements = [
            (AID_SP.to_vec(), SP_TCPIP.to_vec()),
            (AID_INET.to_vec(), ip),
        ];
        put_address(data, size, &elements)
    }
    fn get_session_desc(c, _this, data, size) {
        let s = play().net.current();
        let (need, capacity) = (80 + s.name.len() as u32 + 1, ld32(size));
        st32(size, need);
        if data == 0 || capacity < need {
            return DPERR_BUFFERTOOSMALL;
        }
        put_desc(data, &s);
        DP_OK
    }
    fn set_session_desc(c, _this, desc, _flags) {
        let mut s = get_desc(desc);
        let mut p = play();
        s.app = p.net.current().app;
        p.net.set_session(&s);
        DP_OK
    }
    fn get_caps(c, _this, caps, _flags) {
        bytes(caps + 4, 36).fill(0);
        // GUARANTEEDOPTIMIZED, ASYNCSUPPORTED, ISHOST
        st32(caps + 4, 0x4 | 0x40 | if play().net.host { 0x2 } else { 0 });
        for (at, v) in [(8, 65536), (16, 8), (20, 1_000_000), (24, 20), (28, 8), (36, 5000)] {
            st32(caps + at, v);
        }
        DP_OK
    }
    fn get_player_caps(c, _this, _id, caps, _flags) {
        bytes(caps + 4, 36).fill(0);
        st32(caps + 8, 65536);
        st32(caps + 24, 20);
        DP_OK
    }
    fn get_player_flags(c, _this, id, flags) {
        let p = play();
        let Some(player) = p.net.player(id) else {
            return DPERR_INVALIDPLAYER;
        };
        st32(flags, (player.flags & 0x300) | if player.local { 0x8 } else { 0 });
        DP_OK
    }
    fn create_group(c, _this, id, _name, _data, _size, _flags) {
        static NEXT: AtomicU32 = AtomicU32::new(0x8000_0100);
        st32(id, NEXT.fetch_add(1, Relaxed));
        DP_OK
    }
    fn ok2(c, _this, _a) { DP_OK }
    fn ok3(c, _this, _a, _b) { DP_OK }
    fn ok4(c, _this, _a, _b, _d) { DP_OK }
    fn ok5(c, _this, _a, _b, _d, _e) { DP_OK }
    fn ok6(c, _this, _a, _b, _d, _e, _f) { DP_OK }

    // ---- IDirectPlayLobby3A: addresses only; the game is never started by a lobby ----

    fn lobby_create_address(c, _this, provider, data_type, data, size, address, address_size) {
        let elements = [
            (AID_SP.to_vec(), bytes(provider, 16).to_vec()),
            element(data_type, size, data),
        ];
        put_address(address, address_size, &elements)
    }
    // Elements of guid, size, data*.
    fn lobby_create_compound_address(c, _this, list, count, address, address_size) {
        if count > 16 {
            return DPERR_INVALIDPARAMS;
        }
        let elements: Vec<_> = (0..count)
            .map(|i| {
                let e = list + 24 * i;
                element(e, ld32(e + 16), ld32(e + 20))
            })
            .collect();
        put_address(address, address_size, &elements)
    }
    fn lobby_enum_address(cpu, _this, callback, address, size, context) {
        let mut at = 0;
        while at + 20 <= size {
            let length = ld32(address + at + 16);
            let args = [address + at, length, address + at + 20, context];
            if imports::call_guest(cpu, callback, &args) == 0 {
                break;
            }
            at = at.saturating_add(20).saturating_add(length);
        }
        DP_OK
    }
    fn lobby_query_interface(c, this, _iid, out) {
        add(&LOBBY_REFS);
        st32(out, this);
        DP_OK
    }
    // DPlayDLL takes a non-zero Release result for an error: the count must be real.
    fn lobby_add_ref(c, _this) { add(&LOBBY_REFS) }
    fn lobby_release(c, _this) { drop_ref(&LOBBY_REFS) }
    fn not_lobbied4(c, _this, _a, _b, _d) { DPERR_NOTLOBBIED }
    fn not_lobbied5(c, _this, _a, _b, _d, _e) { DPERR_NOTLOBBIED }
    fn not_lobbied6(c, _this, _a, _b, _d, _e, _f) { DPERR_NOTLOBBIED }
    fn run_application(c, _this, _a, _b, _d, _e) { DPERR_UNSUPPORTED }
}

/// The network is serviced at every message pump too, so a host answers joins and relays
/// messages while its game is busy elsewhere.
unsafe extern "C" fn pump(_cpu: *mut Cpu) {
    let mut p = play();
    if p.net.open {
        p.poll();
    }
}

pub fn register_all() {
    let define = |interface: &str, methods: &[(&str, GuestFn)]| {
        let dll = if interface.starts_with("IDirectPlayLobby") {
            LOBBY
        } else {
            COM
        };
        for &(method, f) in methods {
            register(dll, &[(&format!("{interface}::{method}"), f)]);
        }
    };
    define(
        "IDirectPlay4A",
        &[
            ("QueryInterface", query_interface),
            ("AddRef", add_ref),
            ("Release", release),
            ("EnumConnections", enum_connections),
            ("InitializeConnection", initialize_connection),
            ("EnumSessions", enum_sessions),
            ("Open", open),
            ("SecureOpen", secure_open),
            ("Close", close),
            ("CreatePlayer", create_player),
            ("DestroyPlayer", destroy_player),
            ("Send", send_message),
            ("SendEx", send_ex),
            ("Receive", receive),
            ("GetMessageCount", get_message_count),
            ("GetMessageQueue", get_message_queue),
            ("EnumPlayers", enum_players),
            ("GetPlayerName", get_player_name),
            ("GetPlayerAddress", get_player_address),
            ("GetSessionDesc", get_session_desc),
            ("SetSessionDesc", set_session_desc),
            ("GetCaps", get_caps),
            ("GetPlayerCaps", get_player_caps),
            ("GetPlayerFlags", get_player_flags),
            ("GetPlayerData", get_player_data),
            ("SetPlayerData", set_player_data),
            ("SetPlayerName", set_player_name),
            ("CreateGroup", create_group),
            ("DestroyGroup", ok2),
            ("AddPlayerToGroup", ok3),
            ("DeletePlayerFromGroup", ok3),
            ("EnumGroups", ok5),
            ("EnumGroupPlayers", ok6),
            ("EnumGroupsInGroup", ok6),
            ("SetGroupData", ok5),
            ("SetGroupName", ok4),
            ("SendChatMessage", ok5),
            ("StartSession", ok3),
            ("CancelMessage", ok3),
            ("CancelPriority", ok4),
            ("Initialize", ok2),
        ],
    );
    define(
        "IDirectPlayLobby3A",
        &[
            ("QueryInterface", lobby_query_interface),
            ("AddRef", lobby_add_ref),
            ("Release", lobby_release),
            ("CreateAddress", lobby_create_address),
            ("CreateCompoundAddress", lobby_create_compound_address),
            ("EnumAddress", lobby_enum_address),
            ("EnumAddressTypes", ok5),
            ("EnumLocalApplications", ok4),
            ("RegisterApplication", ok3),
            ("UnregisterApplication", ok3),
            ("GetConnectionSettings", not_lobbied4),
            ("SetConnectionSettings", not_lobbied4),
            ("SetLobbyMessageEvent", not_lobbied4),
            ("Connect", not_lobbied4),
            ("ConnectEx", not_lobbied5),
            ("SendLobbyMessage", not_lobbied5),
            ("ReceiveLobbyMessage", not_lobbied6),
            ("RunApplication", run_application),
            ("WaitForConnectionSettings", ok2),
        ],
    );
    register_class(c"{D1EB6D20-8923-11D0-9D97-00A0C90A43CB}", create);
    register_class(c"{2FE8F810-B2A5-11D0-A787-0000F803ABFC}", create_lobby);
    // SAFETY: a hook with the signature asked for.
    unsafe { c::rc_add_pump_hook(pump) };
}
