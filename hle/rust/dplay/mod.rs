// SPDX-License-Identifier: MIT
//! DirectPlay 4 ([`dp4`]) and DirectPlay 8 ([`dp8`]) on our own network ([`net`]).

mod dp4;
mod dp8;
mod net;

#[no_mangle]
pub extern "C" fn rc_hle_dplay() {
    dp8::register_all();
    dp4::register_all();
}
