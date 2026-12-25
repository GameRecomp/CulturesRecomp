// SPDX-License-Identifier: MIT
//! DirectShow, for playing a movie file: the filter graph and the interfaces games use with it
//! (`IGraphBuilder`, `IMediaControl`, `IMediaEvent(Ex)`, `IVideoWindow`, `IBasicAudio`,
//! `IBasicVideo`, `IMediaPosition`, `IMediaSeeking`), and the multimedia streams (amstream)
//! that decode into DirectDraw surfaces.
//!
//! `RenderFile` opens an MPEG-1 system stream. While the graph runs, the movie is decoded at
//! the clock's pace whenever the program pumps messages or asks for events: its pictures go to
//! the window as they are (the game's own frames are not drawn meanwhile) and its sound into a
//! platform stream. At the end the graph reports `EC_COMPLETE`, through `GetEvent` and, if the
//! program asked for it, a message to its window.
//!
//! Every interface of a graph is its own guest block that names the graph.

use crate::api::*;
use crate::host;
use crate::kernel32::file;
use rc_mpeg::Mpeg;
use rc_runtime::clock;
use rc_runtime::hostfs;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};

const COM: &str = "DSHOW_COM";
const S_OK: u32 = 0;
const E_FAIL: u32 = 0x8000_4005;
const E_ABORT: u32 = 0x8000_4004;
const E_NOINTERFACE: u32 = 0x8000_4002;
const VFW_E_NOT_FOUND: u32 = 0x8004_0216;
const EC_COMPLETE: u32 = 1;
const MS_S_ENDOFSTREAM: u32 = 0x40003;
const MS_E_NOSTREAM: u32 = 0x8004_0410;
/// The data1 of MSPID_PrimaryVideo.
const PRIMARY_VIDEO: u32 = 0xa35f_f56a;
const GRAPHS: usize = 8;
/// The sound is decoded ahead of the picture by the stream's buffer, as a sound card plays it.
const AUDIO_LEAD: f64 = 0.1;

#[derive(Clone, Copy, PartialEq)]
enum Iface {
    Graph,
    Control,
    Event,
    Window,
    Audio,
    Video,
    Position,
    Seeking,
}

const IFACES: [Iface; 8] = [
    Iface::Graph,
    Iface::Control,
    Iface::Event,
    Iface::Window,
    Iface::Audio,
    Iface::Video,
    Iface::Position,
    Iface::Seeking,
];

/// The first dword of each interface's IID (all distinct).
const IIDS: [u32; 8] = [
    0x56a8_68a9,
    0x56a8_68b1,
    0x56a8_68c0,
    0x56a8_68b4,
    0x56a8_68b3,
    0x56a8_68b5,
    0x56a8_68b2,
    0x36b7_3880,
];

/// (name, whether it has `IDispatch`'s methods, its own methods)
const INTERFACES: [(&str, bool, &[&str]); 8] = [
    (
        "IGraphBuilder",
        false,
        &[
            "AddFilter",
            "RemoveFilter",
            "EnumFilters",
            "FindFilterByName",
            "ConnectDirect",
            "Reconnect",
            "Disconnect",
            "SetDefaultSyncSource",
            "Connect",
            "Render",
            "RenderFile",
            "AddSourceFilter",
            "SetLogFile",
            "Abort",
            "ShouldOperationContinue",
        ],
    ),
    (
        "IMediaControl",
        true,
        &[
            "Run",
            "Pause",
            "Stop",
            "GetState",
            "RenderFile",
            "AddSourceFilter",
            "get_FilterCollection",
            "get_RegFilterCollection",
            "StopWhenReady",
        ],
    ),
    (
        "IMediaEventEx",
        true,
        &[
            "GetEventHandle",
            "GetEvent",
            "WaitForCompletion",
            "CancelDefaultHandling",
            "RestoreDefaultHandling",
            "FreeEventParams",
            "SetNotifyWindow",
            "SetNotifyFlags",
            "GetNotifyFlags",
        ],
    ),
    (
        "IVideoWindow",
        true,
        &[
            "put_Caption",
            "get_Caption",
            "put_WindowStyle",
            "get_WindowStyle",
            "put_WindowStyleEx",
            "get_WindowStyleEx",
            "put_AutoShow",
            "get_AutoShow",
            "put_WindowState",
            "get_WindowState",
            "put_BackgroundPalette",
            "get_BackgroundPalette",
            "put_Visible",
            "get_Visible",
            "put_Left",
            "get_Left",
            "put_Width",
            "get_Width",
            "put_Top",
            "get_Top",
            "put_Height",
            "get_Height",
            "put_Owner",
            "get_Owner",
            "put_MessageDrain",
            "get_MessageDrain",
            "get_BorderColor",
            "put_BorderColor",
            "get_FullScreenMode",
            "put_FullScreenMode",
            "SetWindowForeground",
            "NotifyOwnerMessage",
            "SetWindowPosition",
            "GetWindowPosition",
            "GetMinIdealImageSize",
            "GetMaxIdealImageSize",
            "GetRestorePosition",
            "HideCursor",
            "IsCursorHidden",
        ],
    ),
    (
        "IBasicAudio",
        true,
        &["put_Volume", "get_Volume", "put_Balance", "get_Balance"],
    ),
    (
        "IBasicVideo",
        true,
        &[
            "get_AvgTimePerFrame",
            "get_BitRate",
            "get_BitErrorRate",
            "get_VideoWidth",
            "get_VideoHeight",
            "put_SourceLeft",
            "get_SourceLeft",
            "put_SourceWidth",
            "get_SourceWidth",
            "put_SourceTop",
            "get_SourceTop",
            "put_SourceHeight",
            "get_SourceHeight",
            "put_DestinationLeft",
            "get_DestinationLeft",
            "put_DestinationWidth",
            "get_DestinationWidth",
            "put_DestinationTop",
            "get_DestinationTop",
            "put_DestinationHeight",
            "get_DestinationHeight",
            "SetSourcePosition",
            "GetSourcePosition",
            "SetDefaultSourcePosition",
            "SetDestinationPosition",
            "GetDestinationPosition",
            "SetDefaultDestinationPosition",
            "GetVideoSize",
            "GetVideoPaletteEntries",
            "GetCurrentImage",
            "IsUsingDefaultSource",
            "IsUsingDefaultDestination",
        ],
    ),
    (
        "IMediaPosition",
        true,
        &[
            "get_Duration",
            "put_CurrentPosition",
            "get_CurrentPosition",
            "get_StopTime",
            "put_StopTime",
            "get_PrerollTime",
            "put_PrerollTime",
            "put_Rate",
            "get_Rate",
            "CanSeekForward",
            "CanSeekBackward",
        ],
    ),
    (
        "IMediaSeeking",
        false,
        &[
            "GetCapabilities",
            "CheckCapabilities",
            "IsFormatSupported",
            "QueryPreferredFormat",
            "GetTimeFormat",
            "IsUsingTimeFormat",
            "SetTimeFormat",
            "GetDuration",
            "GetStopPosition",
            "GetCurrentPosition",
            "ConvertTimeFormat",
            "SetPositions",
            "GetPositions",
            "GetAvailable",
            "SetRate",
            "GetRate",
            "GetPreroll",
        ],
    ),
];

/// The multimedia stream's interfaces: the stream, its video stream, a sample.
#[derive(Clone, Copy)]
enum Am {
    Stream,
    Media,
    Sample,
}

const AM_INTERFACES: [(&str, &[&str]); 3] = [
    (
        "IAMMultiMediaStream",
        &[
            "QueryInterface",
            "AddRef",
            "Release",
            "GetInformation",
            "GetMediaStream",
            "EnumMediaStreams",
            "GetState",
            "SetState",
            "GetTime",
            "GetDuration",
            "Seek",
            "GetEndOfStreamEventHandle",
            "Initialize",
            "GetFilterGraph",
            "GetFilter",
            "AddMediaStream",
            "OpenFile",
            "OpenMoniker",
            "Render",
        ],
    ),
    (
        "IDirectDrawMediaStream",
        &[
            "QueryInterface",
            "AddRef",
            "Release",
            "GetMultiMediaStream",
            "GetInformation",
            "SetSameFormat",
            "AllocateSample",
            "CreateSharedSample",
            "SendEndOfStream",
            "GetFormat",
            "SetFormat",
            "GetDirectDraw",
            "SetDirectDraw",
            "CreateSample",
            "GetTimePerFrame",
        ],
    ),
    (
        "IDirectDrawStreamSample",
        &[
            "QueryInterface",
            "AddRef",
            "Release",
            "GetMediaStream",
            "GetSampleTimes",
            "SetSampleTimes",
            "Update",
            "CompletionStatus",
            "GetSurface",
            "SetRect",
        ],
    ),
];

/// An open movie: the decoder and how far it has got.
struct Movie {
    mpeg: Mpeg,
    /// Seconds decoded up to.
    time: f64,
    /// The decoders' own times: the end of the last picture and audio frame.
    video_time: f64,
    audio_time: f64,
    ended: bool,
}

impl Movie {
    fn frame_time(&self) -> f64 {
        let fps = self.mpeg.framerate();
        1.0 / if fps > 0.0 { fps } else { 25.0 }
    }

    /// Decode `seconds` further: the last picture decoded (0x00RRGGBB, width, height) and how
    /// many there were; the sound goes to `pcm`.
    fn decode(&mut self, seconds: f64, pcm: *mut host::Pcm) -> (Option<Picture>, u32) {
        let video_target = self.time + seconds;
        let audio_target = video_target + AUDIO_LEAD;
        let (mut picture, mut pictures) = (None, 0);
        let mut video_done = false;
        let mut audio_done = pcm.is_null();
        while !video_done || !audio_done {
            if self.video_time < video_target && !video_done {
                match self.mpeg.decode_video() {
                    Some(f) => {
                        self.video_time = f.time + self.frame_time();
                        picture = Some(f);
                        pictures += 1;
                    }
                    None => video_done = true,
                }
            } else {
                video_done = true;
            }
            if self.audio_time < audio_target && !audio_done {
                match self.mpeg.decode_audio() {
                    Some(s) => {
                        let rate = f64::from(self.mpeg.samplerate().max(1));
                        self.audio_time = s.time + rc_mpeg::SAMPLES_PER_FRAME as f64 / rate;
                        let samples: Vec<i16> = s
                            .interleaved
                            .iter()
                            .map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16)
                            .collect();
                        // SAFETY: the stream copies the samples.
                        unsafe {
                            host::pcm_put(pcm, samples.as_ptr().cast(), 2 * samples.len() as u32);
                        }
                    }
                    None => audio_done = true,
                }
            } else {
                audio_done = true;
            }
        }
        self.time = video_target;
        self.ended = self.mpeg.video_ended();
        let picture = picture.map(|f| {
            let rgb = f
                .to_rgba()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| u32::from_be_bytes([0, p[0], p[1], p[2]]))
                .collect();
            Picture {
                rgb,
                w: f.width,
                h: f.height,
            }
        });
        (picture, pictures)
    }

    fn rewind(&mut self) {
        self.mpeg.rewind();
        (self.time, self.video_time, self.audio_time) = (0.0, 0.0, 0.0);
        self.ended = false;
    }
}

struct Picture {
    rgb: Vec<u32>,
    w: u32,
    h: u32,
}

struct Graph {
    refs: u32,
    iface: [u32; 8],
    movie: Option<Movie>,
    running: bool,
    done: bool,
    reported: bool,
    /// Clock when playback (re)started, less the time already played.
    started_ms: u64,
    pcm: *mut host::Pcm,
    notify: (u32, u32, u32),
    volume: i32,
    frames: u32,
    /// As a multimedia stream: its streams' guest objects.
    video_stream: u32,
    audio_stream: u32,
}

// SAFETY: the platform's stream handle, used by one guest thread at a time.
unsafe impl Send for Graph {}

static TABLE: Mutex<Vec<Option<Graph>>> = Mutex::new(Vec::new());

fn graphs() -> MutexGuard<'static, Vec<Option<Graph>>> {
    lock(&TABLE)
}

impl Graph {
    fn new(refs: u32) -> Graph {
        Graph {
            refs,
            iface: [0; 8],
            movie: None,
            running: false,
            done: false,
            reported: false,
            started_ms: 0,
            pcm: std::ptr::null_mut(),
            notify: (0, 0, 0),
            volume: 0,
            frames: 0,
            video_stream: 0,
            audio_stream: 0,
        }
    }

    fn close_sound(&mut self) {
        if !self.pcm.is_null() {
            // SAFETY: the graph's stream, freed once.
            unsafe { host::pcm_free(self.pcm) };
            self.pcm = std::ptr::null_mut();
        }
    }

    fn close(&mut self) {
        self.movie = None;
        self.close_sound();
        self.running = false;
    }

    fn pause_sound(&self, paused: bool) {
        if !self.pcm.is_null() {
            // SAFETY: the graph's stream.
            unsafe { host::pcm_pause(self.pcm, paused) };
        }
    }

    fn start(&mut self) {
        let time = self.movie.as_ref().map_or(0.0, |m| m.time);
        self.started_ms = clock::ticks_ms().wrapping_sub((time * 1000.0) as u64);
        self.running = true;
        self.pause_sound(false);
    }

    /// Open the movie at a guest path: `S_OK` or an error.
    fn open(&mut self, path: u32) -> u32 {
        let path = wide(path, 1023);
        self.close();
        (self.done, self.reported, self.frames) = (false, false, 0);
        let shown = String::from_utf8_lossy(&path);
        let Some(host) = file::guest_file(&path) else {
            eprintln!("DirectShow: \"{shown}\": not found");
            return VFW_E_NOT_FOUND;
        };
        let Some(mut mpeg) = hostfs::read(&host.0).ok().and_then(Mpeg::new) else {
            eprintln!("DirectShow: \"{shown}\": not an MPEG-1 system stream");
            return E_FAIL;
        };
        let rate = mpeg.samplerate();
        if rate != 0 {
            // SAFETY: no requirements.
            {
                if host::audio_open(44100, 2) {
                    self.pcm = host::pcm_open(rate as i32, 2, 16);
                }
            }
        }
        mpeg.rewind();
        self.movie = Some(Movie {
            mpeg,
            time: 0.0,
            video_time: 0.0,
            audio_time: 0.0,
            ended: false,
        });
        S_OK
    }

    fn size(&self) -> (u32, u32) {
        self.movie
            .as_ref()
            .map_or((0, 0), |m| (m.mpeg.width(), m.mpeg.height()))
    }

    fn time(&self) -> f64 {
        self.movie.as_ref().map_or(0.0, |m| m.time)
    }

    fn duration(&self) -> f64 {
        self.movie.as_ref().map_or(0.0, |m| m.mpeg.duration())
    }
}

/// Decode up to the clock; the end posts `EC_COMPLETE`. A multimedia stream decodes when its
/// samples are updated instead.
fn advance(i: usize) {
    let (picture, notify) = {
        let mut t = graphs();
        let Some(g) = t.get_mut(i).and_then(Option::as_mut) else {
            return;
        };
        if !g.running || g.done || g.video_stream != 0 {
            return;
        }
        let target = clock::ticks_ms().wrapping_sub(g.started_ms) as f64 / 1000.0;
        let pcm = g.pcm;
        let Some(m) = g.movie.as_mut() else {
            return;
        };
        let behind = target - m.time;
        let mut picture = None;
        if behind > 0.0 {
            let (p, n) = m.decode(behind.min(0.5), pcm);
            picture = p;
            g.frames += n;
        }
        let mut notify = None;
        if g.movie.as_ref().is_some_and(|m| m.ended) {
            g.done = true;
            g.running = false;
            notify = (g.notify.0 != 0).then_some(g.notify);
        }
        (picture, notify)
    };
    // SAFETY: a frame of the size given; a window of the program.
    unsafe {
        if let Some(p) = picture {
            host::present(p.rgb.as_ptr(), p.w as i32, p.h as i32, p.w as i32);
        }
        if let Some((hwnd, message, param)) = notify {
            crate::user32::input::post(hwnd, message, 0, param);
        }
    }
}

unsafe extern "C" fn advance_all(_cpu: *mut Cpu) {
    let n = graphs().len();
    for i in 0..n {
        advance(i);
    }
}

fn vtable(k: Iface) -> u32 {
    static TABLES: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];
    let cell = &TABLES[k as usize];
    if cell.load(Relaxed) == 0 {
        let (name, dispatch, own) = INTERFACES[k as usize];
        let dispatch_methods: &[&str] = if dispatch {
            &["GetTypeInfoCount", "GetTypeInfo", "GetIDsOfNames", "Invoke"]
        } else {
            &[]
        };
        let methods = [
            &["QueryInterface", "AddRef", "Release"],
            dispatch_methods,
            own,
        ]
        .concat();
        cell.store(com_vtable(COM, name, &methods), Relaxed);
    }
    cell.load(Relaxed)
}

/// The guest interface of graph `i`.
fn interface(t: &mut [Option<Graph>], i: usize, k: Iface) -> u32 {
    let Some(g) = t[i].as_mut() else {
        return 0;
    };
    if g.iface[k as usize] == 0 {
        let p = vm::heap_alloc(0, 8, false);
        st32(p, vtable(k));
        st32(p + 4, i as u32);
        g.iface[k as usize] = p;
    }
    g.iface[k as usize]
}

/// A multimedia stream's guest block: vtable, graph, kind, (a sample) its surface. Each holds
/// a reference.
fn am_object(t: &mut [Option<Graph>], i: usize, kind: Am, surface: u32) -> u32 {
    static TABLES: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
    let cell = &TABLES[kind as usize];
    if cell.load(Relaxed) == 0 {
        let (name, methods) = AM_INTERFACES[kind as usize];
        cell.store(com_vtable(COM, name, methods), Relaxed);
    }
    if let Some(g) = t[i].as_mut() {
        g.refs += 1;
    }
    let p = vm::heap_alloc(0, 16, true);
    st32(p, cell.load(Relaxed));
    st32(p + 4, i as u32);
    st32(p + 8, kind as u32);
    st32(p + 12, surface);
    p
}

/// The graph of a method's `this`.
fn this_index(t: &[Option<Graph>], this: u32) -> usize {
    let i = if this != 0 {
        ld32(this + 4) as usize
    } else {
        GRAPHS
    };
    if t.get(i).is_none_or(Option::is_none) {
        fatal(&format!("DirectShow: bad this pointer {this:#x}"));
    }
    i
}

/// Run `f` on the graph behind `this`.
fn with<R>(this: u32, f: impl FnOnce(&mut Graph) -> R) -> R {
    let mut t = graphs();
    let i = this_index(&t, this);
    f(t[i].as_mut().expect("checked"))
}

/// A new graph's index.
fn new_graph(t: &mut Vec<Option<Graph>>, refs: u32) -> Option<usize> {
    let i = match t.iter().position(Option::is_none) {
        Some(i) => i,
        None if t.len() < GRAPHS => {
            t.push(None);
            t.len() - 1
        }
        None => return None,
    };
    t[i] = Some(Graph::new(refs));
    Some(i)
}

unsafe extern "C" fn create(_cpu: *mut Cpu, iid: u32) -> u32 {
    static HOOKED: AtomicBool = AtomicBool::new(false);
    if !HOOKED.swap(true, Relaxed) {
        crate::user32::input::add_pump_hook(advance_all);
    }
    let mut t = graphs();
    let Some(i) = new_graph(&mut t, 1) else {
        return 0;
    };
    let first = ld32(iid);
    let k = IIDS
        .iter()
        .position(|&id| id == first)
        .map_or(Iface::Graph, |k| IFACES[k]);
    interface(&mut t, i, k)
}

unsafe extern "C" fn create_stream(_cpu: *mut Cpu, _iid: u32) -> u32 {
    let mut t = graphs();
    match new_graph(&mut t, 0) {
        Some(i) => am_object(&mut t, i, Am::Stream, 0),
        None => 0,
    }
}

fn put64(p: u32, v: u64) {
    st32(p, v as u32);
    st32(p + 4, (v >> 32) as u32);
}

fn put(p: u32, v: u32) {
    if p != 0 {
        st32(p, v);
    }
}

stdcall! {
    // ---- IUnknown ----
    fn query_interface(c, this, iid, out) {
        let first = ld32(iid);
        let mut t = graphs();
        let i = this_index(&t, this);
        // IUnknown {00000000-...} and IMediaEvent (0x56a868b6): the event interface covers it.
        let k = IIDS.iter().position(|&id| id == first).map(|k| IFACES[k]).or(match first {
            0 => Some(Iface::Graph),
            0x56a8_68b6 => Some(Iface::Event),
            _ => None,
        });
        let Some(k) = k else {
            st32(out, 0);
            return E_NOINTERFACE;
        };
        if let Some(g) = t[i].as_mut() {
            g.refs += 1;
        }
        st32(out, interface(&mut t, i, k));
        S_OK
    }
    fn add_ref(c, this) {
        with(this, |g| {
            g.refs += 1;
            g.refs
        })
    }
    fn release(c, this) {
        let mut t = graphs();
        let i = this_index(&t, this);
        let Some(g) = t[i].as_mut() else {
            return 0;
        };
        g.refs = g.refs.saturating_sub(1);
        let refs = g.refs;
        if refs == 0 {
            g.close();
            t[i] = None;
        }
        refs
    }

    // ---- IGraphBuilder ----
    fn render_file(c, this, path, _playlist) { with(this, |g| g.open(path)) }

    // ---- IMediaControl ----
    fn run(c, this) {
        with(this, |g| {
            if g.movie.is_some() && !g.running && !g.done {
                g.start();
            }
        });
        S_OK
    }
    fn pause(c, this) {
        with(this, |g| {
            g.running = false;
            g.pause_sound(true);
        });
        S_OK
    }
    fn stop(c, this) {
        with(this, |g| {
            g.running = false;
            if !g.pcm.is_null() {
                host::pcm_clear(g.pcm);
            }
            if let Some(m) = g.movie.as_mut() {
                m.rewind();
            }
        });
        S_OK
    }
    // 0 stopped, 1 paused, 2 running.
    fn get_state(c, this, _timeout, state) {
        let i = this_index(&graphs(), this);
        advance(i);
        st32(state, if with(this, |g| g.running) { 2 } else { 0 });
        S_OK
    }

    // ---- IMediaEventEx ----
    fn get_event(c, this, code, param1, param2, _timeout) {
        let i = this_index(&graphs(), this);
        advance(i);
        let report = with(this, |g| {
            let report = g.done && !g.reported;
            g.reported |= report;
            report
        });
        if !report {
            return E_ABORT;
        }
        st32(code, EC_COMPLETE);
        st32(param1, 0);
        st32(param2, 0);
        S_OK
    }
    fn wait_for_completion(c, this, timeout, code) {
        let i = this_index(&graphs(), this);
        let limit = if timeout == u32::MAX { 1 << 40 } else { u64::from(timeout) };
        let until = clock::ticks_ms() + limit;
        while with(this, |g| g.running && !g.done) && clock::ticks_ms() < until {
            crate::user32::input::pump_events();
            advance(i);
            clock::sleep_ms(5);
        }
        let done = with(this, |g| g.done);
        st32(code, if done { EC_COMPLETE } else { 0 });
        if done { S_OK } else { E_ABORT }
    }
    fn get_event_handle(c, _this, handle) {
        st32(handle, 0);
        S_OK
    }
    fn set_notify_window(c, this, hwnd, message, param) {
        with(this, |g| g.notify = (hwnd, message, param));
        S_OK
    }
    fn get_notify_flags(c, _this, flags) {
        st32(flags, 0);
        S_OK
    }

    // ---- settings with no effect on how the movie is shown ----
    fn ok1(c, _this) { S_OK }
    fn ok2(c, _this, _a) { S_OK }
    fn ok3(c, _this, _a, _b) { S_OK }
    fn ok4(c, _this, _a, _b, _d) { S_OK }
    fn ok5(c, _this, _a, _b, _d, _e) { S_OK }
    fn put_zero(c, _this, out) {
        put(out, 0);
        S_OK
    }
    fn put_volume(c, this, volume) {
        with(this, |g| {
            g.volume = volume as i32;
            if !g.pcm.is_null() {
                let gain = if g.volume <= -10000 { 0.0 } else { 10f32.powf(g.volume as f32 / 2000.0) };
                host::pcm_gain(g.pcm, gain);
            }
        });
        S_OK
    }
    fn get_volume(c, this, out) {
        st32(out, with(this, |g| g.volume) as u32);
        S_OK
    }
    // Seconds, as doubles.
    fn get_duration_seconds(c, this, out) {
        put64(out, with(this, |g| g.duration()).to_bits());
        S_OK
    }
    fn get_current_position(c, this, out) {
        let i = this_index(&graphs(), this);
        advance(i);
        put64(out, with(this, |g| g.time()).to_bits());
        S_OK
    }
    fn get_video_width(c, this, out) {
        st32(out, with(this, |g| g.size().0));
        S_OK
    }
    fn get_video_height(c, this, out) {
        st32(out, with(this, |g| g.size().1));
        S_OK
    }

    // ---- the multimedia stream: frames into DirectDraw surfaces ----
    fn am_query_interface(c, this, _iid, out) {
        with(this, |g| g.refs += 1);
        st32(out, this);
        S_OK
    }
    // Video makes the stream that samples come from; audio with the default renderer plays
    // through the platform.
    fn add_media_stream(c, this, _object, purpose, _flags, out) {
        let video = ld32(purpose) == PRIMARY_VIDEO;
        let mut t = graphs();
        let i = this_index(&t, this);
        let stream = am_object(&mut t, i, Am::Media, 0);
        if let Some(g) = t[i].as_mut() {
            if video {
                g.video_stream = stream;
            } else {
                g.audio_stream = stream;
            }
        }
        put(out, stream);
        S_OK
    }
    fn open_file(c, this, path, _flags) {
        with(this, |g| {
            let result = g.open(path);
            if g.audio_stream == 0 {
                g.close_sound(); // no audio stream asked for: the movie stays silent
            }
            result
        })
    }
    fn get_media_stream(c, this, purpose, out) {
        let video = ld32(purpose) == PRIMARY_VIDEO;
        let stream = with(this, |g| if video { g.video_stream } else { g.audio_stream });
        st32(out, stream);
        if stream != 0 { S_OK } else { MS_E_NOSTREAM }
    }
    // 1 run, 0 stop.
    fn set_state(c, this, state) {
        with(this, |g| {
            if state == 1 {
                if g.movie.is_some() && !g.running {
                    g.start();
                }
            } else {
                g.running = false;
                g.pause_sound(true);
            }
        });
        S_OK
    }
    fn am_get_state(c, this, out) {
        st32(out, with(this, |g| g.running).into());
        S_OK
    }
    // 100 ns units.
    fn get_stream_time(c, this, out) {
        put64(out, (with(this, |g| g.time()) * 1e7) as u64);
        S_OK
    }
    fn get_stream_duration(c, this, out) {
        put64(out, (with(this, |g| g.duration()) * 1e7) as u64);
        S_OK
    }
    // Only back to the start.
    fn seek(c, this, lo, hi) {
        with(this, |g| {
            if let Some(m) = g.movie.as_mut().filter(|_| lo == 0 && hi == 0) {
                m.rewind();
                g.done = false;
                g.frames = 0;
                g.started_ms = clock::ticks_ms();
            }
        });
        S_OK
    }
    // The movie's size, into the current and the desired DDSURFACEDESC.
    fn get_format(c, this, current, palette, desired, flags) {
        let (w, h) = with(this, |g| g.size());
        for d in [current, desired] {
            if d != 0 && w != 0 {
                st32(d + 4, ld32(d + 4) | 0x6); // DDSD_HEIGHT | DDSD_WIDTH
                st32(d + 8, h);
                st32(d + 12, w);
            }
        }
        put(palette, 0);
        put(flags, 0);
        S_OK
    }
    fn create_sample(c, this, surface, _rect, _flags, out) {
        let (w, h) = with(this, |g| g.size());
        // None given: the stream makes one of the movie's size.
        let surface = if surface != 0 {
            surface
        } else if w != 0 {
            crate::ddraw::offscreen(w, h)
        } else {
            crate::ddraw::offscreen(320, 240)
        };
        let mut t = graphs();
        let i = this_index(&t, this);
        st32(out, am_object(&mut t, i, Am::Sample, surface));
        S_OK
    }
    fn get_time_per_frame(c, this, out) {
        let fps = with(this, |g| g.movie.as_ref().map_or(25.0, |m| m.mpeg.framerate()));
        put64(out, (1e7 / if fps > 0.0 { fps } else { 25.0 }) as u64);
        S_OK
    }
    // The next frame, when it is due, into the sample's surface.
    fn update(c, this, _flags, _event, _apc, _context) {
        let surface = ld32(this + 12);
        let due = with(this, |g| {
            if g.movie.is_none() || g.done {
                return None;
            }
            if !g.running {
                g.start();
            }
            let step = g.movie.as_ref()?.frame_time();
            Some(g.started_ms.wrapping_add((f64::from(g.frames) * step * 1000.0) as u64))
        });
        let Some(due) = due else {
            return MS_S_ENDOFSTREAM;
        };
        let now = clock::ticks_ms();
        if due > now {
            clock::sleep_ms((due - now).min(1000) as u32);
        }
        // Decode until a picture comes (with its sound).
        let picture = with(this, |g| {
            let pcm = g.pcm;
            let m = g.movie.as_mut()?;
            let step = m.frame_time();
            for _ in 0..16 {
                if m.ended {
                    break;
                }
                let (p, n) = m.decode(step, pcm);
                g.frames += n;
                if p.is_some() {
                    return p;
                }
            }
            None
        });
        match picture {
            Some(p) => {
                crate::ddraw::put_picture(surface, &p.rgb, p.w, p.h);
                S_OK
            }
            None => {
                with(this, |g| g.done = true);
                MS_S_ENDOFSTREAM
            }
        }
    }
    fn get_surface(c, this, out, rect) {
        put(out, ld32(this + 12));
        if rect != 0 {
            let (w, h) = with(this, |g| g.size());
            for (i, v) in [0, 0, w, h].into_iter().enumerate() {
                st32(rect + 4 * i as u32, v);
            }
        }
        S_OK
    }
    // The update is always complete.
    fn completion_status(c, this, _flags, _timeout) {
        if with(this, |g| g.done) { MS_S_ENDOFSTREAM } else { S_OK }
    }
}

#[no_mangle]
pub extern "C" fn rc_hle_dshow() {
    let define = |interface: &str, methods: &[(&str, GuestFn)]| {
        for &(method, f) in methods {
            register(COM, &[(&format!("{interface}::{method}"), f)]);
        }
    };
    for (interface, ..) in INTERFACES {
        define(
            interface,
            &[
                ("QueryInterface", query_interface),
                ("AddRef", add_ref),
                ("Release", release),
            ],
        );
    }
    define(
        "IGraphBuilder",
        &[
            ("RenderFile", render_file),
            ("SetLogFile", ok2),
            ("Abort", ok1),
            ("AddFilter", ok3),
            ("Render", ok2),
        ],
    );
    define(
        "IMediaControl",
        &[
            ("Run", run),
            ("Pause", pause),
            ("Stop", stop),
            ("StopWhenReady", stop),
            ("GetState", get_state),
        ],
    );
    define(
        "IMediaEventEx",
        &[
            ("GetEvent", get_event),
            ("WaitForCompletion", wait_for_completion),
            ("GetEventHandle", get_event_handle),
            ("FreeEventParams", ok4),
            ("SetNotifyWindow", set_notify_window),
            ("SetNotifyFlags", ok2),
            ("GetNotifyFlags", get_notify_flags),
            ("CancelDefaultHandling", ok2),
            ("RestoreDefaultHandling", ok2),
        ],
    );
    // The picture always fills the window: where the program puts its video window, and how,
    // changes nothing.
    for method in [
        "put_Owner",
        "put_WindowStyle",
        "put_WindowStyleEx",
        "put_Visible",
        "put_AutoShow",
        "put_MessageDrain",
        "put_FullScreenMode",
        "put_WindowState",
        "put_BackgroundPalette",
        "put_BorderColor",
        "put_Left",
        "put_Top",
        "put_Width",
        "put_Height",
        "SetWindowForeground",
        "HideCursor",
    ] {
        define("IVideoWindow", &[(method, ok2)]);
    }
    define(
        "IVideoWindow",
        &[
            ("get_Visible", put_zero),
            ("get_FullScreenMode", put_zero),
            ("SetWindowPosition", ok5),
            ("NotifyOwnerMessage", ok5),
        ],
    );
    define(
        "IBasicAudio",
        &[
            ("put_Volume", put_volume),
            ("get_Volume", get_volume),
            ("put_Balance", ok2),
        ],
    );
    define(
        "IBasicVideo",
        &[
            ("get_VideoWidth", get_video_width),
            ("get_VideoHeight", get_video_height),
            ("SetDestinationPosition", ok5),
            ("SetSourcePosition", ok5),
            ("SetDefaultDestinationPosition", ok1),
            ("SetDefaultSourcePosition", ok1),
            ("GetVideoSize", ok3),
        ],
    );
    define(
        "IMediaPosition",
        &[
            ("get_Duration", get_duration_seconds),
            ("get_CurrentPosition", get_current_position),
            ("put_CurrentPosition", ok3),
            ("put_Rate", ok3),
        ],
    );
    define(
        "IMediaSeeking",
        &[
            ("SetTimeFormat", ok2),
            ("SetPositions", ok5),
            ("SetRate", ok3),
            ("GetCapabilities", put_zero),
        ],
    );
    for (interface, _) in AM_INTERFACES {
        define(
            interface,
            &[
                ("QueryInterface", am_query_interface),
                ("AddRef", add_ref),
                ("Release", release),
            ],
        );
    }
    define(
        "IAMMultiMediaStream",
        &[
            ("Initialize", ok4),
            ("AddMediaStream", add_media_stream),
            ("OpenFile", open_file),
            ("GetMediaStream", get_media_stream),
            ("SetState", set_state),
            ("GetState", am_get_state),
            ("GetTime", get_stream_time),
            ("GetDuration", get_stream_duration),
            ("Seek", seek),
        ],
    );
    define(
        "IDirectDrawMediaStream",
        &[
            ("GetFormat", get_format),
            ("SetFormat", ok3),
            ("SetDirectDraw", ok2),
            ("CreateSample", create_sample),
            ("GetTimePerFrame", get_time_per_frame),
        ],
    );
    define(
        "IDirectDrawStreamSample",
        &[
            ("Update", update),
            ("GetSurface", get_surface),
            ("SetRect", ok2),
            ("CompletionStatus", completion_status),
        ],
    );
    register_class(c"{E436EBB3-524F-11CE-9F53-0020AF0BA770}", create); // CLSID_FilterGraph
    register_class(c"{49C47CE5-9BA4-11D0-8212-00C04FC32C45}", create_stream); // AMMultiMediaStream
}
