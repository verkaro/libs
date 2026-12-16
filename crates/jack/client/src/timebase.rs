//! Being JACK's timebase master: saying where the bar and beat are. `jack` has no safe way to,
//! so this is `jack-sys`'s callback. Written here, for belinda (2026-12-16).

use std::ffi::{c_int, c_void};
use std::io;

use crate::Bbt;

/// Who says where bar and beat are.
pub trait Ruler: Sync {
    /// Where they are at `frame`; `None` says nothing for it. Called on JACK's thread, after
    /// the period's process callback, so it may not allocate, lock or block.
    fn bbt(&self, frame: u32) -> Option<Bbt>;
}

/// Makes `client` the timebase master, saying what `ruler` says, if no other client is: `false`
/// if one is. It asks the server, so not on JACK's thread.
///
/// # Safety
///
/// `ruler` must stay where it is until the client has been deactivated or closed: releasing the
/// timebase doesn't wait for a call that's under way.
pub unsafe fn take_timebase<R: Ruler>(client: &jack::Client, ruler: *const R) -> io::Result<bool> {
    // SAFETY: the client is open, and the caller keeps `ruler` while it's called.
    let done = unsafe {
        jack_sys::jack_set_timebase_callback(client.raw(), 1, Some(say::<R>), ruler.cast_mut().cast())
    };
    match done {
        0 => Ok(true),
        libc::EBUSY => Ok(false),
        e => Err(io::Error::other(format!("JACK won't make this client its timebase master ({e})"))),
    }
}

/// Gives the timebase up. Nothing happens if the client isn't the master.
pub fn release_timebase(client: &jack::Client) {
    // SAFETY: the client is open. An error only says it wasn't the master.
    unsafe { jack_sys::jack_release_timebase(client.raw()) };
}

unsafe extern "C" fn say<R: Ruler>(
    _: jack_sys::jack_transport_state_t,
    _: jack_sys::jack_nframes_t,
    pos: *mut jack_sys::jack_position_t,
    _: c_int,
    ruler: *mut c_void,
) {
    // SAFETY: `take_timebase`'s caller keeps the ruler; JACK gives a position to be written,
    // and `TransportPosition` is that struct (`repr(transparent)`).
    let (ruler, pos) = unsafe { (&*ruler.cast::<R>(), &mut *pos.cast::<jack::TransportPosition>()) };
    if let Some(b) = ruler.bbt(pos.frame()) {
        // What can't be said (`jack` checks) is left unsaid.
        let _ = pos.set_bbt(Some(jack::TransportBBT {
            bar: b.bar as usize,
            beat: b.beat as usize,
            tick: b.tick as usize,
            sig_num: b.beats_per_bar,
            sig_denom: b.beat_type,
            ticks_per_beat: b.ticks_per_beat,
            bpm: b.bpm,
            bar_start_tick: b.bar_start_tick,
        }));
    }
}
