// SPDX-License-Identifier: MIT
//! The network under our DirectPlay 4 and 8: sessions found on the LAN, one host per session
//! that numbers the players and relays their messages, players with names and data. Recompiled
//! programs talk to each other with it, not to Windows' DirectPlay.
//!
//! Discovery: a UDP query to port 47624 (broadcast, 127.0.0.1, `RC_DPLAY_HOST` and an address
//! the player typed), answered by every host with its session. Play: one TCP connection from
//! each client to the host. Player ids come from the host, from 0x100 up.
//!
//! What arrives is queued as [`Event`]s, which the front end takes after every call that reads
//! the network.

use std::io::{ErrorKind, Read, Write};
use std::net::{
    Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, ToSocketAddrs, UdpSocket,
};
use std::time::{Duration, Instant};

pub const NAME: usize = 64;
pub const APPDATA: usize = 256;
pub const PLAYERS: usize = 64;
const DISCOVERY_PORT: u16 = 47624;
const CONNS: usize = 16;
const FOUND: usize = 16;
/// A player record on the wire: id, flags, short and long name, data size, data.
const RECORD: usize = 8 + 2 * NAME + 4;
/// A session on the wire (a discovery answer after "CDPR").
const SESSION: usize = 16 + 16 + 4 + 4 + 4 + 2 + NAME + 4 + APPDATA;

// Frames on the TCP connection: u32 length (of the type and payload), u8 type.
const F_WELCOME: u8 = 1;
const F_CREATE_REQ: u8 = 2;
const F_PLAYER_ID: u8 = 3;
const F_PLAYER_NEW: u8 = 4;
const F_PLAYER_GONE: u8 = 5;
const F_DATA: u8 = 6;
const F_DESTROY_REQ: u8 = 7;
const F_PLAYER_SET: u8 = 8;
const F_SESSION: u8 = 9;

#[derive(Clone, Default)]
pub struct Session {
    pub instance: [u8; 16],
    pub app: [u8; 16],
    pub max_players: u32,
    pub cur_players: u32,
    pub flags: u32,
    pub name: Vec<u8>,
    /// The front end's: DirectPlay 4's four user words, ...
    pub app_data: Vec<u8>,
}

#[derive(Clone, Default)]
pub struct Player {
    pub local: bool,
    pub id: u32,
    /// The front end's, sent with the player.
    pub flags: u32,
    pub short_name: Vec<u8>,
    pub long_name: Vec<u8>,
    /// Player data, shared with every machine.
    pub data: Vec<u8>,
    /// The front end's, this machine only.
    pub context: u32,
    /// Host: the connection that owns it (`None`: the host).
    pub(super) conn: Option<usize>,
}

pub enum Event {
    /// `existing`: was there when we joined.
    PlayerNew(Player, bool),
    PlayerGone(Player),
    /// Its names or data changed.
    PlayerData(Player),
    Receive {
        from: u32,
        to: u32,
        data: Vec<u8>,
    },
    SessionLost,
    /// Client: the host changed it.
    SessionChanged,
}

/// A name as it is kept: at most `NAME - 1` bytes, up to a NUL.
pub fn name(s: &[u8]) -> Vec<u8> {
    let n = s.iter().position(|&b| b == 0).unwrap_or(s.len());
    s[..n.min(NAME - 1)].to_vec()
}

struct Conn {
    stream: Option<TcpStream>,
    input: Vec<u8>,
}

struct Found {
    session: Session,
    /// The host's TCP address.
    addr: SocketAddr,
}

#[derive(Default)]
pub struct Net {
    pub open: bool,
    pub host: bool,
    session: Session,
    pub players: Vec<Option<Player>>,
    next_id: u32,
    udp: Option<UdpSocket>,
    listener: Option<TcpListener>,
    /// Host: its clients; client: `conns[0]` is the host.
    conns: Vec<Conn>,
    /// Client: a player waiting for its id.
    pending_id: u32,
    welcomed: bool,
    events: Vec<Event>,
    found: Vec<Found>,
    discovery: Option<UdpSocket>,
    /// When the last discovery query went out, while asking.
    asked: Option<Instant>,
    extra_host: String,
}

fn put_fixed(out: &mut Vec<u8>, data: &[u8], n: usize) {
    let k = data.len().min(n);
    out.extend_from_slice(&data[..k]);
    out.resize(out.len() + n - k, 0);
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn pack_player(p: &Player) -> Vec<u8> {
    let mut out = Vec::with_capacity(RECORD + p.data.len());
    out.extend_from_slice(&p.id.to_le_bytes());
    out.extend_from_slice(&p.flags.to_le_bytes());
    put_fixed(&mut out, &p.short_name, NAME);
    put_fixed(&mut out, &p.long_name, NAME);
    out.extend_from_slice(&(p.data.len() as u32).to_le_bytes());
    out.extend_from_slice(&p.data);
    out
}

/// A player record and its length.
fn unpack_player(b: &[u8]) -> Option<(Player, usize)> {
    if b.len() < RECORD {
        return None;
    }
    let size = u32_at(b, RECORD - 4) as usize;
    let data = b.get(RECORD..RECORD.checked_add(size)?)?.to_vec();
    let p = Player {
        id: u32_at(b, 0),
        flags: u32_at(b, 4),
        short_name: name(&b[8..8 + NAME]),
        long_name: name(&b[8 + NAME..8 + 2 * NAME]),
        data,
        ..Player::default()
    };
    Some((p, RECORD + size))
}

fn put_session(s: &Session, port: u16) -> Vec<u8> {
    let mut r = Vec::with_capacity(SESSION);
    r.extend_from_slice(&s.instance);
    r.extend_from_slice(&s.app);
    for v in [s.max_players, s.cur_players, s.flags] {
        r.extend_from_slice(&v.to_le_bytes());
    }
    r.extend_from_slice(&port.to_le_bytes());
    put_fixed(&mut r, &s.name, NAME);
    r.extend_from_slice(&(s.app_data.len() as u32).to_le_bytes());
    put_fixed(&mut r, &s.app_data, APPDATA);
    r
}

/// The session and its TCP port.
fn get_session(r: &[u8]) -> Option<(Session, u16)> {
    if r.len() < SESSION {
        return None;
    }
    let mut s = Session::default();
    s.instance.copy_from_slice(&r[..16]);
    s.app.copy_from_slice(&r[16..32]);
    (s.max_players, s.cur_players, s.flags) = (u32_at(r, 32), u32_at(r, 36), u32_at(r, 40));
    let port = u16::from_le_bytes([r[44], r[45]]);
    s.name = name(&r[46..46 + NAME]);
    let size = (u32_at(r, 46 + NAME) as usize).min(APPDATA);
    s.app_data = r[50 + NAME..50 + NAME + size].to_vec();
    Some((s, port))
}

/// Send one frame, waiting while the socket's buffer is full.
fn send_frame(c: &mut Conn, kind: u8, data: &[u8]) {
    let Some(s) = c.stream.as_mut() else {
        return;
    };
    let mut frame = Vec::with_capacity(5 + data.len());
    frame.extend_from_slice(&(data.len() as u32 + 1).to_le_bytes());
    frame.push(kind);
    frame.extend_from_slice(data);
    let until = Instant::now() + Duration::from_secs(5);
    let mut at = 0;
    while at < frame.len() && Instant::now() < until {
        match s.write(&frame[at..]) {
            Ok(n) => at += n,
            Err(e) if e.kind() == ErrorKind::WouldBlock => sleep(1),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => break, // the next read finds the connection gone
        }
    }
}

pub fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn data_frame(from: u32, to: u32, data: &[u8]) -> Vec<u8> {
    [&from.to_le_bytes()[..], &to.to_le_bytes(), data].concat()
}

impl Net {
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    pub fn players(&self) -> impl Iterator<Item = &Player> {
        self.players.iter().flatten()
    }

    pub fn player_count(&self) -> u32 {
        self.players().count() as u32
    }

    pub fn player(&self, id: u32) -> Option<&Player> {
        self.players().find(|p| p.id == id)
    }

    pub fn player_mut(&mut self, id: u32) -> Option<&mut Player> {
        self.players.iter_mut().flatten().find(|p| p.id == id)
    }

    fn add_player(&mut self, p: Player) -> bool {
        if let Some(slot) = self.players.iter_mut().find(|s| s.is_none()) {
            *slot = Some(p);
        } else if self.players.len() < PLAYERS {
            self.players.push(Some(p));
        } else {
            return false;
        }
        true
    }

    fn remove_player(&mut self, id: u32) -> Option<Player> {
        self.players
            .iter_mut()
            .find(|p| p.as_ref().is_some_and(|p| p.id == id))?
            .take()
    }

    fn broadcast(&mut self, kind: u8, data: &[u8], except: Option<usize>) {
        for (i, c) in self.conns.iter_mut().enumerate() {
            if Some(i) != except {
                send_frame(c, kind, data);
            }
        }
    }

    fn gone(&mut self, id: u32) {
        if let Some(p) = self.remove_player(id) {
            self.events.push(Event::PlayerGone(p));
        }
    }

    fn here(&self, from: u32, to: u32) -> bool {
        self.players()
            .any(|p| p.local && if to != 0 { p.id == to } else { p.id != from })
    }

    /// Deliver a message here (to a local player, or to everyone but the sender) and, on the
    /// host, pass it to the connections that own its target.
    fn route(&mut self, from: u32, to: u32, data: &[u8], from_conn: Option<usize>) {
        if self.here(from, to) {
            self.events.push(Event::Receive {
                from,
                to,
                data: data.to_vec(),
            });
        }
        if !self.host {
            return;
        }
        let frame = data_frame(from, to, data);
        for i in 0..self.conns.len() {
            if Some(i) == from_conn {
                continue;
            }
            let wanted = to == 0 || self.players().any(|p| p.id == to && p.conn == Some(i));
            if wanted {
                send_frame(&mut self.conns[i], F_DATA, &frame);
            }
        }
    }

    fn handle_frame(&mut self, ci: usize, kind: u8, b: &[u8]) {
        let id = (b.len() >= 4).then(|| u32_at(b, 0));
        match kind {
            F_CREATE_REQ if self.host => {
                // A client's new player.
                if let Some((mut p, _)) = unpack_player(b) {
                    p.id = self.next_id;
                    self.next_id += 1;
                    p.conn = Some(ci);
                    if self.add_player(p.clone()) {
                        send_frame(&mut self.conns[ci], F_PLAYER_ID, &p.id.to_le_bytes());
                        self.broadcast(F_PLAYER_NEW, &pack_player(&p), Some(ci));
                        self.events.push(Event::PlayerNew(p, false));
                    }
                }
            }
            F_DESTROY_REQ if self.host => {
                if let Some(id) = id.filter(|&id| self.player(id).is_some()) {
                    self.broadcast(F_PLAYER_GONE, &id.to_le_bytes(), Some(ci));
                    self.gone(id);
                }
            }
            F_WELCOME => {
                // Client: the session's players.
                let mut at = 0;
                while let Some((mut p, n)) = unpack_player(&b[at..]) {
                    at += n;
                    p.conn = Some(0);
                    if self.player(p.id).is_none() && self.add_player(p.clone()) {
                        self.events.push(Event::PlayerNew(p, true));
                    }
                }
                self.welcomed = true;
            }
            F_PLAYER_ID => self.pending_id = id.unwrap_or(self.pending_id),
            F_PLAYER_NEW => {
                if let Some((mut p, _)) = unpack_player(b) {
                    p.conn = Some(0);
                    if self.player(p.id).is_none() && self.add_player(p.clone()) {
                        self.events.push(Event::PlayerNew(p, false));
                    }
                }
            }
            F_PLAYER_SET => {
                // New names and data: keep them, pass them on (host), tell the game.
                let Some((p, _)) = unpack_player(b) else {
                    return;
                };
                let Some(q) = self.player_mut(p.id).filter(|q| !q.local) else {
                    return;
                };
                (q.short_name, q.long_name, q.data) = (p.short_name, p.long_name, p.data);
                let q = q.clone();
                if self.host {
                    self.broadcast(F_PLAYER_SET, &pack_player(&q), Some(ci));
                }
                self.events.push(Event::PlayerData(q));
            }
            F_PLAYER_GONE => {
                if let Some(id) = id {
                    self.gone(id);
                }
            }
            F_SESSION if !self.host => {
                if let Some((s, _)) = get_session(b) {
                    self.session = s;
                    self.events.push(Event::SessionChanged);
                }
            }
            F_DATA if b.len() >= 8 => {
                self.route(u32_at(b, 0), u32_at(b, 4), &b[8..], Some(ci));
            }
            _ => {}
        }
    }

    fn drop_conn(&mut self, ci: usize) {
        self.conns[ci].stream = None;
        if self.host {
            let gone: Vec<u32> = self
                .players()
                .filter(|p| !p.local && p.conn == Some(ci))
                .map(|p| p.id)
                .collect();
            for id in gone {
                self.broadcast(F_PLAYER_GONE, &id.to_le_bytes(), Some(ci));
                self.gone(id);
            }
        } else {
            self.open = false;
            self.events.push(Event::SessionLost);
        }
    }

    fn listen_port(&self) -> u16 {
        self.listener
            .as_ref()
            .and_then(|l| l.local_addr().ok())
            .map_or(0, |a| a.port())
    }

    fn answer_queries(&mut self) {
        let mut buf = [0; 4096];
        while let Some(udp) = &self.udp {
            let Ok((n, from)) = udp.recv_from(&mut buf) else {
                break;
            };
            if n >= 4 && &buf[..4] == b"CDPQ" {
                self.session.cur_players = self.player_count();
                let port = self.listen_port();
                let r = [&b"CDPR"[..], &put_session(&self.session, port)].concat();
                if let Some(udp) = &self.udp {
                    let _ = udp.send_to(&r, from);
                }
            }
        }
    }

    fn accept(&mut self) {
        while let Some(Ok((stream, _))) = self.listener.as_ref().map(TcpListener::accept) {
            let ci = match self.conns.iter().position(|c| c.stream.is_none()) {
                Some(i) => i,
                None if self.conns.len() < CONNS => {
                    self.conns.push(Conn {
                        stream: None,
                        input: Vec::new(),
                    });
                    self.conns.len() - 1
                }
                None => continue,
            };
            let _ = stream.set_nonblocking(true);
            let _ = stream.set_nodelay(true);
            self.conns[ci] = Conn {
                stream: Some(stream),
                input: Vec::new(),
            };
            // Welcome: the players so far.
            let all: Vec<u8> = self.players().flat_map(pack_player).collect();
            send_frame(&mut self.conns[ci], F_WELCOME, &all);
        }
    }

    /// Take what arrived.
    pub fn poll(&mut self) {
        if self.host {
            self.answer_queries();
            self.accept();
        }
        let mut buf = [0; 4096];
        for ci in 0..self.conns.len() {
            while let Some(s) = self.conns.get_mut(ci).and_then(|c| c.stream.as_mut()) {
                match s.read(&mut buf) {
                    Ok(0) => {
                        self.drop_conn(ci);
                        break;
                    }
                    Ok(n) => self.conns[ci].input.extend_from_slice(&buf[..n]),
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => {
                        self.drop_conn(ci);
                        break;
                    }
                }
                let input = std::mem::take(&mut self.conns[ci].input);
                let mut at = 0;
                while input.len() - at >= 5 {
                    let len = u32_at(&input, at) as usize;
                    if len == 0 || input.len() - at - 4 < len {
                        break;
                    }
                    self.handle_frame(ci, input[at + 4], &input[at + 5..at + 4 + len]);
                    at += 4 + len;
                }
                self.conns[ci].input = input[at..].to_vec();
            }
        }
    }

    // ---- discovery ----

    /// Ask who is there. `extra` is one more address to ask (what the player typed). Answers
    /// are collected by [`Net::enum_poll`]; asking again keeps the sessions found unless
    /// `forget`.
    pub fn enum_start(&mut self, extra: Option<&str>, forget: bool) {
        if let Some(e) = extra {
            self.extra_host = e.to_string();
        }
        if forget {
            self.found.clear();
        }
        if self.discovery.is_none() {
            let Ok(s) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else {
                return;
            };
            let _ = s.set_broadcast(true);
            let _ = s.set_nonblocking(true);
            self.discovery = Some(s);
        }
        let env = std::env::var("RC_DPLAY_HOST").ok();
        let targets = [
            Some("255.255.255.255"),
            Some("127.0.0.1"),
            env.as_deref(),
            Some(self.extra_host.as_str()),
        ];
        for t in targets.into_iter().flatten().filter(|t| !t.is_empty()) {
            let to = (t, DISCOVERY_PORT)
                .to_socket_addrs()
                .ok()
                .and_then(|mut a| a.find(SocketAddr::is_ipv4));
            if let (Some(to), Some(s)) = (to, &self.discovery) {
                let _ = s.send_to(b"CDPQ", to);
            }
        }
        self.asked = Some(Instant::now());
    }

    pub fn enum_poll(&mut self) {
        let mut r = [0; 1024];
        while let Some(Ok((n, from))) = self.discovery.as_ref().map(|s| s.recv_from(&mut r)) {
            if n < 4 + SESSION || &r[..4] != b"CDPR" {
                continue;
            }
            let Some((session, port)) = get_session(&r[4..n]) else {
                continue;
            };
            let addr = SocketAddr::new(from.ip(), port);
            let new = Found { session, addr };
            let count = self.found.len();
            match self
                .found
                .iter_mut()
                .find(|f| f.session.instance == new.session.instance)
            {
                Some(f) => *f = new,
                None if count < FOUND => self.found.push(new),
                None => {}
            }
        }
    }

    /// How long ago the last query went out, while asking.
    pub fn enum_age(&self) -> Option<Duration> {
        self.asked.map(|a| a.elapsed())
    }

    pub fn enum_stop(&mut self) {
        self.discovery = None;
        self.asked = None;
    }

    pub fn sessions(&self) -> Vec<Session> {
        self.found.iter().map(|f| f.session.clone()).collect()
    }

    /// Where a session found is hosted.
    pub fn session_host(&self, instance: &[u8; 16]) -> Option<(String, u16)> {
        let f = self
            .found
            .iter()
            .find(|f| &f.session.instance == instance)?;
        Some((f.addr.ip().to_string(), f.addr.port()))
    }

    // ---- sessions ----

    /// Host a session (the instance GUID is made here).
    pub fn host(&mut self, s: &Session) -> bool {
        self.enum_stop();
        self.close();
        self.session = s.clone();
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let mut x = seed as u64 ^ u64::from(std::process::id()) << 32 | 1;
        for b in &mut self.session.instance {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *b = (x >> 24) as u8;
        }
        self.next_id = 0x100;
        match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, DISCOVERY_PORT)) {
            Ok(u) => {
                let _ = u.set_nonblocking(true);
                self.udp = Some(u);
            }
            Err(_) => eprintln!(
                "[dplay] discovery port {DISCOVERY_PORT} is taken: others will not find this game"
            ),
        }
        match TcpListener::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)) {
            Ok(l) if l.set_nonblocking(true).is_ok() => self.listener = Some(l),
            _ => {
                eprintln!("[dplay] cannot listen for players");
                self.close();
                return false;
            }
        }
        self.host = true;
        self.open = true;
        true
    }

    /// Join a session that was found.
    pub fn join(&mut self, instance: &[u8; 16]) -> bool {
        self.enum_poll();
        let Some(f) = self.found.iter().find(|f| &f.session.instance == instance) else {
            return false;
        };
        let (session, addr) = (f.session.clone(), f.addr);
        self.enum_stop();
        self.close();
        let Ok(stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(3)) else {
            return false;
        };
        let _ = stream.set_nonblocking(true);
        let _ = stream.set_nodelay(true);
        self.conns = vec![Conn {
            stream: Some(stream),
            input: Vec::new(),
        }];
        self.session = session;
        self.open = true;
        // The welcome with the players so far.
        let until = Instant::now() + Duration::from_secs(3);
        while !self.welcomed && self.open && Instant::now() < until {
            self.poll();
            sleep(5);
        }
        self.open
    }

    /// The host answers queries with it, clients are told.
    pub fn set_session(&mut self, s: &Session) {
        let instance = self.session.instance;
        self.session = s.clone();
        self.session.instance = instance;
        if self.host {
            self.session.cur_players = self.player_count();
            let r = put_session(&self.session, self.listen_port());
            self.broadcast(F_SESSION, &r, None);
        }
    }

    pub fn current(&mut self) -> Session {
        self.session.cur_players = self.player_count();
        self.session.clone()
    }

    pub fn close(&mut self) {
        let discovery = self.discovery.take();
        let (found, asked) = (std::mem::take(&mut self.found), self.asked);
        let extra_host = std::mem::take(&mut self.extra_host);
        let events = std::mem::take(&mut self.events);
        *self = Net {
            discovery,
            found,
            asked,
            extra_host,
            events,
            ..Net::default()
        };
    }

    // ---- players and messages ----

    /// The host numbers it (a client waits up to 3 s); 0 on failure.
    pub fn create_player(&mut self, new: Player) -> u32 {
        if !self.open {
            return 0;
        }
        let mut p = Player {
            short_name: name(&new.short_name),
            long_name: name(&new.long_name),
            local: true,
            ..new
        };
        if self.host {
            p.id = self.next_id;
            self.next_id += 1;
        } else {
            self.pending_id = 0;
            let record = pack_player(&p);
            if let Some(c) = self.conns.first_mut() {
                send_frame(c, F_CREATE_REQ, &record);
            }
            let until = Instant::now() + Duration::from_secs(3);
            while self.pending_id == 0 && self.open && Instant::now() < until {
                self.poll();
                sleep(5);
            }
            if self.pending_id == 0 {
                return 0;
            }
            p.id = self.pending_id;
            p.conn = Some(0);
        }
        if !self.add_player(p.clone()) {
            return 0;
        }
        if self.host {
            self.broadcast(F_PLAYER_NEW, &pack_player(&p), None);
        }
        p.id
    }

    pub fn destroy_player(&mut self, id: u32) -> bool {
        if self.remove_player(id).is_none() {
            return false;
        }
        if self.host {
            self.broadcast(F_PLAYER_GONE, &id.to_le_bytes(), None);
        } else if let Some(c) = self.conns.first_mut() {
            send_frame(c, F_DESTROY_REQ, &id.to_le_bytes());
        }
        true
    }

    /// New names and data (`None`: keep), sent to every machine unless `local_only`.
    pub fn set_player(
        &mut self,
        id: u32,
        names: Option<(&[u8], &[u8])>,
        data: Option<&[u8]>,
        local_only: bool,
    ) -> bool {
        let Some(p) = self.player_mut(id) else {
            return false;
        };
        if let Some((s, l)) = names {
            (p.short_name, p.long_name) = (name(s), name(l));
        }
        if let Some(d) = data {
            p.data = d.to_vec();
        }
        let record = pack_player(p);
        if !local_only {
            self.broadcast(F_PLAYER_SET, &record, None);
        }
        true
    }

    /// The address a player plays from (the host knows its clients').
    pub fn player_ip(&self, id: u32) -> String {
        self.player(id)
            .filter(|p| self.host && !p.local)
            .and_then(|p| self.conns.get(p.conn?)?.stream.as_ref()?.peer_addr().ok())
            .map_or_else(|| "127.0.0.1".to_string(), |a| a.ip().to_string())
    }

    /// A message to one player or (`to` = 0) to everyone else.
    pub fn send(&mut self, from: u32, to: u32, data: &[u8]) {
        if self.host {
            self.route(from, to, data, None);
            return;
        }
        let local = to != 0 && self.player(to).is_some_and(|p| p.local);
        if !local {
            if let Some(c) = self.conns.first_mut() {
                send_frame(c, F_DATA, &data_frame(from, to, data));
            }
        }
        // Local players other than the sender get theirs here.
        if self.here(from, to) {
            self.events.push(Event::Receive {
                from,
                to,
                data: data.to_vec(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_and_join_exchange_messages() {
        let mut host = Net::default();
        let mut session = Session {
            name: b"test".to_vec(),
            max_players: 4,
            ..Session::default()
        };
        session.app = [7; 16];
        assert!(host.host(&session));
        let port = host.listen_port();
        let instance = host.current().instance;
        let p = host.create_player(Player {
            short_name: b"host".to_vec(),
            ..Player::default()
        });
        assert_eq!(p, 0x100);

        let mut client = Net::default();
        client.found.push(Found {
            session: host.current(),
            addr: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        });
        let joined = std::thread::spawn(move || {
            assert!(client.join(&instance));
            let id = client.create_player(Player {
                short_name: b"guest".to_vec(),
                ..Player::default()
            });
            client.send(id, 0, b"hello");
            (client, id)
        });
        let mut got = None;
        let until = Instant::now() + Duration::from_secs(5);
        while got.is_none() && Instant::now() < until {
            host.poll();
            got = host.take_events().into_iter().find_map(|e| match e {
                Event::Receive { from, data, .. } => Some((from, data)),
                _ => None,
            });
            sleep(2);
        }
        let (client, id) = joined.join().unwrap();
        assert_eq!(got, Some((id, b"hello".to_vec())));
        assert_eq!(client.player_count(), 2);
    }
}
