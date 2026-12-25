// SPDX-License-Identifier: MIT
//! WinMM: the millisecond clock, a wave output that reports no device (so that code wanting
//! one, Bink without Miles, does without sound), and CD audio through MCI ([`mci`]).

mod mci;

use crate::api::*;
use rc_runtime::{clock, thread};

const MMSYSERR_NODRIVER: u32 = 6;

stdcall! {
    fn time_get_time(c) {
        thread::yield_now();
        thread::poll();
        clock::ticks_ms() as u32
    }
    fn wave_out_open(c, _h, _device, _format, _callback, _instance, _flags) { MMSYSERR_NODRIVER }
    // Calls on a device that cannot have been opened.
    fn wave_out1(c, _a) { MMSYSERR_NODRIVER }
    fn wave_out2(c, _a, _b) { MMSYSERR_NODRIVER }
    fn wave_out3(c, _a, _b, _d) { MMSYSERR_NODRIVER }
}

#[no_mangle]
pub extern "C" fn rc_hle_winmm() {
    register(
        "WINMM.dll",
        &[
            ("timeGetTime", time_get_time),
            ("waveOutOpen", wave_out_open),
            ("waveOutClose", wave_out1),
            ("waveOutReset", wave_out1),
            ("waveOutPause", wave_out1),
            ("waveOutRestart", wave_out1),
            ("waveOutSetVolume", wave_out2),
            ("waveOutWrite", wave_out3),
            ("waveOutPrepareHeader", wave_out3),
            ("waveOutUnprepareHeader", wave_out3),
        ],
    );
    mci::register_all();
}
