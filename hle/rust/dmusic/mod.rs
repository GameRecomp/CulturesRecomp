// SPDX-License-Identifier: MIT
//! DirectMusic, as far as the games use it.
//!
//! Cultures 1 only creates the DirectMusic object (`IDirectMusic2`) to see that DirectX 7 is
//! installed, and releases it again. The C2 engine's music driver (`gedx8musicdrv.dll`) uses
//! the performance, the loader, segments, audio paths and the composer of DirectX 8. Segments
//! play through [`player`], a small DLS synthesizer.
//!
//! Objects are a guest block with the vtable and the host object's index; vtables hold
//! reserved import addresses named after the methods, so a method without an implementation
//! stops with its name.

mod dls;
mod player;
mod riff;
mod segment;

use crate::api::*;
use crate::kernel32::file;
use dls::Collection;
use player::Player;
use rc_runtime::clock;
use rc_runtime::hostfs;
use segment::{Segment, Variations, PPQ};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

const COM: &str = "DMUSIC_COM";
const S_OK: u32 = 0;
const S_FALSE: u32 = 1;
const DMUS_E_NOT_FOUND: u32 = 0x8878_1193;
const DMUS_E_NO_AUDIOPATH_CONFIG: u32 = 0x8878_1213;
/// The data1 of GUID_PerfMasterVolume.
const PERF_MASTER_VOLUME: u32 = 0xd2ac_28b1;
const OBJECTS: usize = 512;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Music,
    Performance,
    Composer,
    Loader,
    Segment,
    State,
    Path,
}

const INTERFACES: [(&str, &[&str]); 7] = [
    (
        "IDirectMusic",
        &[
            "QueryInterface",
            "AddRef",
            "Release",
            "EnumPort",
            "CreateMusicBuffer",
            "CreatePort",
            "EnumMasterClock",
            "GetMasterClock",
            "SetMasterClock",
            "Activate",
            "GetDefaultPort",
            "SetDirectSound",
            "SetExternalMasterClock",
        ],
    ),
    (
        "IDirectMusicPerformance8",
        &[
            "QueryInterface",
            "AddRef",
            "Release",
            "Init",
            "PlaySegment",
            "Stop",
            "GetSegmentState",
            "SetPrepareTime",
            "GetPrepareTime",
            "SetBumperLength",
            "GetBumperLength",
            "SendPMsg",
            "MusicToReferenceTime",
            "ReferenceToMusicTime",
            "IsPlaying",
            "GetTime",
            "AllocPMsg",
            "FreePMsg",
            "GetGraph",
            "SetGraph",
            "SetNotificationHandle",
            "GetNotificationPMsg",
            "AddNotificationType",
            "RemoveNotificationType",
            "AddPort",
            "RemovePort",
            "AssignPChannelBlock",
            "AssignPChannel",
            "PChannelInfo",
            "DownloadInstrument",
            "Invalidate",
            "GetParam",
            "SetParam",
            "GetGlobalParam",
            "SetGlobalParam",
            "GetLatencyTime",
            "GetQueueTime",
            "AdjustTime",
            "CloseDown",
            "GetResolvedTime",
            "MIDIToMusic",
            "MusicToMIDI",
            "TimeToRhythm",
            "RhythmToTime",
            "InitAudio",
            "PlaySegmentEx",
            "StopEx",
            "ClonePMsg",
            "CreateAudioPath",
            "CreateStandardAudioPath",
            "SetDefaultAudioPath",
            "GetDefaultAudioPath",
            "GetParamEx",
            "SetParamEx",
        ],
    ),
    (
        "IDirectMusicComposer8",
        &[
            "QueryInterface",
            "AddRef",
            "Release",
            "ComposeSegmentFromTemplate",
            "ComposeSegmentFromShape",
            "ComposeTransition",
            "AutoTransition",
            "ComposeTemplateFromShape",
            "ChangeChordMap",
        ],
    ),
    (
        "IDirectMusicLoader8",
        &[
            "QueryInterface",
            "AddRef",
            "Release",
            "GetObject",
            "SetObject",
            "SetSearchDirectory",
            "ScanDirectory",
            "CacheObject",
            "ReleaseObject",
            "ClearCache",
            "EnableCache",
            "EnumObject",
            "CollectGarbage",
            "ReleaseObjectByUnknown",
            "LoadObjectFromFile",
        ],
    ),
    (
        "IDirectMusicSegment8",
        &[
            "QueryInterface",
            "AddRef",
            "Release",
            "GetLength",
            "SetLength",
            "GetRepeats",
            "SetRepeats",
            "GetDefaultResolution",
            "SetDefaultResolution",
            "GetTrack",
            "GetTrackGroup",
            "InsertTrack",
            "RemoveTrack",
            "InitPlay",
            "GetGraph",
            "SetGraph",
            "AddNotificationType",
            "RemoveNotificationType",
            "GetParam",
            "SetParam",
            "Clone",
            "SetStartPoint",
            "GetStartPoint",
            "SetLoopPoints",
            "GetLoopPoints",
            "SetPChannelsUsed",
            "SetTrackConfig",
            "GetAudioPathConfig",
            "Compose",
            "Download",
            "Unload",
        ],
    ),
    (
        "IDirectMusicSegmentState8",
        &[
            "QueryInterface",
            "AddRef",
            "Release",
            "GetRepeats",
            "GetSegment",
            "GetStartTime",
            "GetSeek",
            "GetStartPoint",
            "SetTrackConfig",
            "GetObjectInPath",
        ],
    ),
    (
        "IDirectMusicAudioPath8",
        &[
            "QueryInterface",
            "AddRef",
            "Release",
            "GetObjectInPath",
            "Activate",
            "SetVolume",
            "ConvertPChannel",
        ],
    ),
];

#[derive(Clone, Copy)]
struct Object {
    kind: Kind,
    refs: u32,
    guest: u32,
    /// A segment: its length and repeats (music time); a state: its segment and start.
    length: u32,
    repeats: u32,
    segment: u32,
    start: u64,
    /// A segment loaded from a file.
    music: Option<usize>,
}

struct Music {
    /// Index 0 stays empty. Objects stay: the guest may hold pointers it has released.
    objects: Vec<Object>,
    segments: Vec<Segment>,
    collections: Vec<(Vec<u8>, Option<Arc<Collection>>)>,
    player: Player,
    random: Option<Variations>,
    search_dir: Vec<u8>,
    default_path: u32,
}

static MUSIC: Mutex<Music> = Mutex::new(Music {
    objects: Vec::new(),
    segments: Vec::new(),
    collections: Vec::new(),
    player: Player::new(),
    random: None,
    search_dir: Vec::new(),
    default_path: 0,
});

fn music() -> MutexGuard<'static, Music> {
    lock(&MUSIC)
}

fn vtable(kind: Kind) -> u32 {
    static TABLES: [OnceLock<u32>; 7] = [const { OnceLock::new() }; 7];
    let (name, methods) = INTERFACES[kind as usize];
    *TABLES[kind as usize].get_or_init(|| com_vtable(COM, name, methods))
}

/// A new object; its guest pointer.
fn new_object(kind: Kind) -> u32 {
    let table = vtable(kind);
    let mut m = music();
    let empty = Object {
        kind,
        refs: 1,
        guest: 0,
        length: 0,
        repeats: 0,
        segment: 0,
        start: 0,
        music: None,
    };
    if m.objects.is_empty() {
        m.objects.push(empty);
    }
    let i = m.objects.len();
    if i == OBJECTS {
        fatal("DirectMusic: out of objects");
    }
    let guest = vm::heap_alloc(0, 8, false);
    st32(guest, table);
    st32(guest + 4, i as u32);
    m.objects.push(Object { guest, ..empty });
    guest
}

impl Music {
    fn object_at(&mut self, p: u32) -> Option<&mut Object> {
        let i = if p != 0 { ld32(p + 4) as usize } else { 0 };
        self.objects.get_mut(i).filter(|_| i != 0)
    }

    fn object(&mut self, p: u32) -> &mut Object {
        match self.object_at(p) {
            Some(o) => o,
            None => fatal(&format!("DirectMusic: bad this pointer {p:#x}")),
        }
    }

    /// The music an object stands for: a segment or a segment state.
    fn music_of(&mut self, p: u32) -> Option<usize> {
        let o = *self.object_at(p)?;
        if o.kind == Kind::State {
            self.object_at(o.segment)?.music
        } else {
            o.music
        }
    }

    fn play(&mut self, segment: u32, secondary: bool) {
        if let Some(i) = self.object_at(segment).and_then(|o| o.music) {
            self.player.play(&self.segments, i, secondary);
        }
    }

    /// A file by guest path, relative names in the search directory.
    fn read(&self, name: &[u8]) -> Option<Vec<u8>> {
        read_in(&self.search_dir, name)
    }

    /// An object's music from a file's bytes.
    fn load(&mut self, data: &[u8]) -> Option<usize> {
        let Music {
            collections,
            random,
            search_dir,
            ..
        } = self;
        let mut collection = |file: &[u8]| {
            if let Some(c) = collections.iter().find(|c| c.0 == file) {
                return c.1.clone();
            }
            let loaded = read_in(search_dir, file)
                .and_then(|d| Collection::load(&d))
                .map(Arc::new);
            collections.push((file.to_vec(), loaded.clone()));
            loaded
        };
        let segment = Segment::load(data, &mut collection, random.get_or_insert_default())?;
        self.segments.push(segment);
        Some(self.segments.len() - 1)
    }
}

fn read_in(search_dir: &[u8], name: &[u8]) -> Option<Vec<u8>> {
    let absolute = name.get(1) == Some(&b':') || name.first() == Some(&b'\\');
    let path = if absolute || search_dir.is_empty() {
        name.to_vec()
    } else {
        [search_dir, b"\\", name].concat()
    };
    let data = file::guest_file(&path).and_then(|f| hostfs::read(&f.0).ok());
    if data.is_none() && trace(c"music") {
        eprintln!("[music] {}: not found", String::from_utf8_lossy(&path));
    }
    data
}

/// A segment object for a file's bytes: its music if it is one, else a silent stand-in.
fn load_object(data: Option<Vec<u8>>, what: &[u8]) -> u32 {
    let p = new_object(Kind::Segment);
    let mut m = music();
    let loaded = data.as_deref().and_then(|d| m.load(d));
    let (length, repeats) = loaded.map_or((16 * PPQ, 0), |i| {
        (m.segments[i].length, m.segments[i].repeats)
    });
    let o = m.object(p);
    (o.length, o.repeats, o.music) = (length, repeats, loaded);
    if trace(c"music") {
        let result = match (loaded, &data) {
            (Some(_), _) => "segment",
            (None, Some(_)) => "not a segment",
            (None, None) => "not found",
        };
        eprintln!("[music] load {}: {result}", String::from_utf8_lossy(what));
    }
    p
}

/// Music time: `PPQ` ticks a quarter note at 120 beats a minute, from the clock.
fn music_now() -> u32 {
    (clock::ticks_ms() * u64::from(PPQ) * 2 / 1000) as u32
}

fn put(p: u32, v: u32) {
    if p != 0 {
        st32(p, v);
    }
}

fn put64(p: u32, v: u64) {
    if p != 0 {
        st32(p, v as u32);
        st32(p + 4, (v >> 32) as u32);
    }
}

unsafe extern "C" fn pump(_cpu: *mut Cpu) {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    let mut m = music();
    let Music {
        player, segments, ..
    } = &mut *m;
    player.pump(segments);
    if trace(c"music") && (CALLS.fetch_add(1, Relaxed) + 1) % 2000 == 0 {
        eprintln!(
            "[music] {} notes, {} without an instrument region, peak {:.0}",
            player.notes, player.missed, player.peak
        );
    }
}

fn new_state(segment: u32) -> u32 {
    let p = new_object(Kind::State);
    let start = music_now();
    let mut m = music();
    let o = m.object(p);
    (o.segment, o.start) = (segment, start.into());
    p
}

stdcall! {
    // ---- every interface ----
    fn query_interface(c, this, _iid, out) {
        let guest = {
            let mut m = music();
            let o = m.object(this);
            o.refs += 1;
            o.guest
        };
        put(out, guest);
        S_OK
    }
    fn add_ref(c, this) {
        let mut m = music();
        let o = m.object(this);
        o.refs += 1;
        o.refs
    }
    // Objects stay; the count is what Release reports.
    fn release(c, this) {
        let mut m = music();
        let o = m.object(this);
        o.refs = o.refs.saturating_sub(1);
        o.refs
    }
    fn ok1(c, _this) { S_OK }
    fn ok2(c, _this, _a) { S_OK }
    fn ok3(c, _this, _a, _b) { S_OK }
    fn ok4(c, _this, _a, _b, _d) { S_OK }
    fn ok6(c, _this, _a, _b, _d, _e, _f) { S_OK }

    // ---- the performance ----
    fn init_audio(c, _this, music_out, dsound, _hwnd, _path_type, _channels, _flags, _params) {
        if music_out != 0 {
            st32(music_out, new_object(Kind::Music));
        }
        put(dsound, 0); // no DirectSound object to hand out
        S_OK
    }
    fn play_segment_ex(c, _this, source, _name, _transition, flags, _start_lo, _start_hi, out, _from, _path) {
        music().play(source, flags & 0x80 != 0); // DMUS_SEGF_SECONDARY
        if out != 0 {
            let known = music().object_at(source).is_some();
            st32(out, new_state(if known { source } else { 0 }));
        }
        S_OK
    }
    fn play_segment(c, _this, segment, flags, _start_lo, _start_hi, out) {
        music().play(segment, flags & 0x80 != 0);
        if out != 0 {
            st32(out, new_state(segment));
        }
        S_OK
    }
    fn is_playing(c, _this, segment, state) {
        let mut m = music();
        let p = if m.object_at(segment).is_some() { segment } else { state };
        let i = m.music_of(p);
        if i.is_some_and(|i| m.player.is_playing(i)) { S_OK } else { S_FALSE }
    }
    // Stop(segment, state, time, flags): a null object stops everything.
    fn stop(c, _this, segment, state, _time, _flags) {
        let p = if segment != 0 { segment } else { state };
        let mut m = music();
        let i = m.music_of(p);
        if i.is_some() || p == 0 {
            m.player.stop(i);
        }
        S_OK
    }
    fn stop_ex(c, _this, object, _time_lo, _time_hi, _flags) {
        let mut m = music();
        let i = m.music_of(object);
        if i.is_some() || object == 0 {
            m.player.stop(i);
        }
        S_OK
    }
    // The master volume (GUID_PerfMasterVolume).
    fn set_global_param(c, _this, guid, data, _size) {
        if guid != 0 && data != 0 && ld32(guid) == PERF_MASTER_VOLUME {
            music().player.set_volume(ld32(data) as i32);
        }
        S_OK
    }
    fn path_set_volume(c, _this, volume, _duration) {
        music().player.set_volume(volume as i32);
        S_OK
    }
    fn get_time(c, _this, reference, ticks) {
        put64(reference, clock::ticks_ms() * 10000);
        put(ticks, music_now());
        S_OK
    }
    fn create_standard_audio_path(c, _this, _type, _channels, _activate, out) {
        put(out, new_object(Kind::Path));
        S_OK
    }
    fn create_audio_path(c, _this, _config, _activate, out) {
        put(out, new_object(Kind::Path));
        S_OK
    }
    fn get_default_audio_path(c, _this, out) {
        let mut p = music().default_path;
        if p == 0 {
            p = new_object(Kind::Path);
            music().default_path = p;
        }
        music().object(p).refs += 1;
        put(out, p);
        S_OK
    }
    fn get_segment_state(c, _this, out, _time) {
        put(out, 0);
        DMUS_E_NOT_FOUND
    }
    // Nothing is known.
    fn get_param(c, _this, _a, _b, _d, _e, _f, _g) { DMUS_E_NOT_FOUND }
    fn get_global_param(c, _this, _a, _b, _d) { DMUS_E_NOT_FOUND }

    // ---- the loader ----
    // DMUS_OBJECTDESC: by file name (in the search directory or a full path) or from memory.
    fn get_object(c, _this, desc, _iid, out) {
        let valid = ld32(desc + 4);
        let mut data = None;
        let mut name = Vec::new();
        if valid & 0x30 != 0 {
            // DMUS_OBJ_FILENAME | DMUS_OBJ_FULLPATH
            name = wide(desc + 312, 1023);
            data = music().read(&name);
        } else if valid & 0x400 != 0 {
            // DMUS_OBJ_MEMORY
            let (size, at) = (ld32(desc + 832), ld32(desc + 840));
            data = (size != 0 && at != 0).then(|| bytes(at, size as usize).to_vec());
            name = b"(memory)".to_vec();
        }
        put(out, load_object(data, &name));
        S_OK
    }
    fn load_object_from_file(c, _this, _class, _iid, file, out) {
        let name = wide(file, 1023);
        let data = music().read(&name);
        put(out, load_object(data, &name));
        S_OK
    }
    fn set_search_directory(c, _this, _class, path, _clear) {
        if path != 0 {
            music().search_dir = wide(path, 1023);
        }
        S_OK
    }

    // ---- segments and their states ----
    fn get_length(c, this, out) {
        put(out, music().object(this).length);
        S_OK
    }
    fn set_length(c, this, length) {
        music().object(this).length = length;
        S_OK
    }
    fn get_repeats(c, this, out) {
        put(out, music().object(this).repeats);
        S_OK
    }
    fn set_repeats(c, this, repeats) {
        let mut m = music();
        let o = m.object(this);
        o.repeats = repeats;
        if let Some(i) = o.music {
            m.segments[i].repeats = repeats;
        }
        S_OK
    }
    fn clone_segment(c, this, _start, _end, out) {
        let (length, repeats) = {
            let mut m = music();
            let o = m.object(this);
            (o.length, o.repeats)
        };
        let p = new_object(Kind::Segment);
        {
            let mut m = music();
            let o = m.object(p);
            (o.length, o.repeats) = (length, repeats);
        }
        put(out, p);
        S_OK
    }
    fn segment_get_param(c, _this, _a, _b, _d, _e, _f, _g) { DMUS_E_NOT_FOUND }
    fn get_segment(c, this, out) {
        let segment = music().object(this).segment;
        put(out, segment);
        if segment != 0 { S_OK } else { DMUS_E_NOT_FOUND }
    }
    fn get_start_time(c, this, out) {
        put(out, music().object(this).start as u32);
        S_OK
    }
    // Segments carry none here; the standard path plays them.
    fn get_audio_path_config(c, _this, out) {
        put(out, 0);
        DMUS_E_NO_AUDIOPATH_CONFIG
    }
    fn get_object_in_path(c, _this, _channel, _stage, _buffer, _guid, _index, _iid, out) {
        put(out, 0);
        DMUS_E_NOT_FOUND
    }
    fn zero2(c, _this, a) {
        put(a, 0);
        S_OK
    }
    fn zero3(c, _this, a, b) {
        put(a, 0);
        put(b, 0);
        S_OK
    }

    // ---- time conversions at 120 beats a minute: ticks <-> 100 ns ----
    fn music_to_reference(c, _this, ticks, out) {
        put64(out, u64::from(ticks) * 10_000_000 / u64::from(PPQ * 2));
        S_OK
    }
    fn reference_to_music(c, _this, lo, hi, out) {
        let time = u64::from(lo) | u64::from(hi) << 32;
        put(out, (time.wrapping_mul(u64::from(PPQ * 2)) / 10_000_000) as u32);
        S_OK
    }
    fn get_resolved_time(c, _this, lo, hi, out, _flags) {
        put64(out, u64::from(lo) | u64::from(hi) << 32);
        S_OK
    }
    fn get_latency_time(c, _this, out) {
        put64(out, clock::ticks_ms() * 10000);
        S_OK
    }

    // ---- the composer: no transition, the next segment plays ----
    fn compose_transition(c, _this, _from, _to, _measure, _command, _flags, _chords, out) {
        put(out, 0);
        S_OK
    }
    fn auto_transition(c, _this, _performance, _to, _command, _flags, _chords, out, state, transition) {
        put(out, 0);
        put(state, 0);
        put(transition, 0);
        S_OK
    }
}

unsafe extern "C" fn create_music(_c: *mut Cpu, _iid: u32) -> u32 {
    new_object(Kind::Music)
}

unsafe extern "C" fn create_performance(_c: *mut Cpu, _iid: u32) -> u32 {
    static HOOKED: AtomicBool = AtomicBool::new(false);
    if !HOOKED.swap(true, Relaxed) {
        crate::user32::input::add_pump_hook(pump);
    }
    new_object(Kind::Performance)
}

unsafe extern "C" fn create_composer(_c: *mut Cpu, _iid: u32) -> u32 {
    new_object(Kind::Composer)
}

unsafe extern "C" fn create_loader(_c: *mut Cpu, _iid: u32) -> u32 {
    new_object(Kind::Loader)
}

unsafe extern "C" fn create_segment(_c: *mut Cpu, _iid: u32) -> u32 {
    let p = new_object(Kind::Segment);
    music().object(p).length = 16 * PPQ;
    p
}

#[no_mangle]
pub extern "C" fn rc_hle_dmusic() {
    for (interface, _) in INTERFACES {
        register(
            COM,
            &[
                (&format!("{interface}::QueryInterface"), query_interface),
                (&format!("{interface}::AddRef"), add_ref),
                (&format!("{interface}::Release"), release),
            ],
        );
    }
    let define = |interface: &str, methods: &[(&str, GuestFn)]| {
        for &(method, f) in methods {
            register(COM, &[(&format!("{interface}::{method}"), f)]);
        }
    };
    define(
        "IDirectMusic",
        &[("Activate", ok2), ("SetDirectSound", ok3)],
    );
    define(
        "IDirectMusicPerformance8",
        &[
            ("Init", ok4),
            ("InitAudio", init_audio),
            ("PlaySegment", play_segment),
            ("PlaySegmentEx", play_segment_ex),
            ("Stop", stop),
            ("StopEx", stop_ex),
            ("IsPlaying", is_playing),
            ("GetTime", get_time),
            ("GetSegmentState", get_segment_state),
            ("SetPrepareTime", ok2),
            ("SetBumperLength", ok2),
            ("SetNotificationHandle", ok4),
            ("AddNotificationType", ok2),
            ("RemoveNotificationType", ok2),
            ("GetParam", get_param),
            ("SetParam", ok6),
            ("GetGlobalParam", get_global_param),
            ("SetGlobalParam", set_global_param),
            ("Invalidate", ok3),
            ("CloseDown", ok1),
            ("CreateAudioPath", create_audio_path),
            ("CreateStandardAudioPath", create_standard_audio_path),
            ("SetDefaultAudioPath", ok2),
            ("GetDefaultAudioPath", get_default_audio_path),
            ("MusicToReferenceTime", music_to_reference),
            ("ReferenceToMusicTime", reference_to_music),
            ("GetResolvedTime", get_resolved_time),
            ("GetLatencyTime", get_latency_time),
            ("GetQueueTime", get_latency_time),
            ("GetPrepareTime", zero2),
            ("GetBumperLength", zero2),
        ],
    );
    define(
        "IDirectMusicLoader8",
        &[
            ("GetObject", get_object),
            ("LoadObjectFromFile", load_object_from_file),
            ("SetObject", ok2),
            ("SetSearchDirectory", set_search_directory),
            ("ScanDirectory", ok4),
            ("CacheObject", ok2),
            ("ReleaseObject", ok2),
            ("ReleaseObjectByUnknown", ok2),
            ("ClearCache", ok2),
            ("EnableCache", ok3),
            ("CollectGarbage", ok1),
        ],
    );
    define(
        "IDirectMusicSegment8",
        &[
            ("GetLength", get_length),
            ("SetLength", set_length),
            ("GetRepeats", get_repeats),
            ("SetRepeats", set_repeats),
            ("Clone", clone_segment),
            ("GetParam", segment_get_param),
            ("SetParam", ok6),
            ("SetStartPoint", ok2),
            ("SetLoopPoints", ok3),
            ("Download", ok2),
            ("Unload", ok2),
            ("AddNotificationType", ok2),
            ("RemoveNotificationType", ok2),
            ("GetAudioPathConfig", get_audio_path_config),
            ("GetStartPoint", zero2),
            ("GetLoopPoints", zero3),
            ("SetPChannelsUsed", ok3),
            ("GetDefaultResolution", zero2),
            ("SetDefaultResolution", ok2),
        ],
    );
    define(
        "IDirectMusicSegmentState8",
        &[
            ("GetSegment", get_segment),
            ("GetStartTime", get_start_time),
            ("GetObjectInPath", get_object_in_path),
            ("GetSeek", zero2),
            ("GetRepeats", zero2),
            ("GetStartPoint", zero2),
        ],
    );
    define(
        "IDirectMusicAudioPath8",
        &[
            ("Activate", ok2),
            ("GetObjectInPath", get_object_in_path),
            ("SetVolume", path_set_volume),
        ],
    );
    define(
        "IDirectMusicComposer8",
        &[
            ("ComposeTransition", compose_transition),
            ("AutoTransition", auto_transition),
        ],
    );
    register_class(c"{636B9F10-0C7D-11D1-95B2-0020AFDC7421}", create_music);
    register_class(
        c"{D2AC2881-B39B-11D1-8704-00600893B1BD}",
        create_performance,
    );
    register_class(c"{D2AC2890-B39B-11D1-8704-00600893B1BD}", create_composer);
    register_class(c"{D2AC2892-B39B-11D1-8704-00600893B1BD}", create_loader);
    register_class(c"{D2AC2882-B39B-11D1-8704-00600893B1BD}", create_segment);
}
