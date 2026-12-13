//! A panel in a Wayland window, for running under a compositor (sway) as well as on a whole
//! screen (Warren, 2026-11-25: a compatibility, KMS staying the first target). What `ui-kms`
//! and `ui-keys` are on the console, this is in a window: two shared-memory buffers to copy a
//! frame into, and the keys and pointer as `ui-keys` gives them. `ui-panel`'s `run` uses it
//! through its `wayland` feature; a panel never calls it itself.
//!
//! By `wayland-client` alone: no toolkit, no xkb, no libwayland linked. `wl_keyboard` sends the
//! kernel's key codes, the ones `ui-keys` reads from evdev, so a [`Key`] is made by
//! [`ui_keys::Held`] as on the console, on the US layout as there. The compositor sends no
//! repeats: they're made here, from its `repeat_info`. The compositor's cursor is hidden and the
//! caller draws `ui-paint`'s, as on the console. Wheel clicks come by `axis_discrete`, and a
//! touchpad's smooth scrolling by `axis`, given as `Pointer::Scroll`.
//!
//! On a scaled output the compositor stretches a window, unless its caller asks for the screen's
//! own pixels ([`Window::own_pixels`]): then the buffers are those (by fractional-scale and
//! viewporter, at buffer scale 1), and the size, pointer positions and scrolling are all in them.
//!
//! Tried headless, on a sway of its own with a virtual pointer and keyboard, by `../sway-try`'s
//! `headless.sh`: a window's pixels are the panel's in memory exactly.

use std::io;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

use ui_keys::{Button, Held, Key, Pointer, State};
use ui_paint::Surface;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::{self, WlBuffer},
    wl_callback::{self, WlCallback},
    wl_compositor::WlCompositor,
    wl_keyboard::{self, WlKeyboard},
    wl_pointer::{self, WlPointer},
    wl_registry::WlRegistry,
    wl_seat::{self, WlSeat},
    wl_shm::{self, WlShm},
    wl_shm_pool::WlShmPool,
    wl_surface::WlSurface,
};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::fractional_scale::v1::client::{
    wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1,
    wp_fractional_scale_v1::{self, WpFractionalScaleV1},
};
use wayland_protocols::wp::viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter};
use wayland_protocols::xdg::shell::client::{
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, XdgToplevel},
    xdg_wm_base::{self, XdgWmBase},
};

/// Whether a compositor is there to open a window in: `WAYLAND_DISPLAY` set.
pub fn available() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

/// What happened, in the order it came.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Key(Key),
    /// In the window's pixels, as `ui-keys`' pointers give them on a screen.
    Pointer(Pointer),
    /// "keyboard plugged in", as the console's loop says it.
    Plugged(String),
    /// A new size, or the first: draw again.
    Resized,
    /// The compositor asked the window to close.
    Closed,
}

/// The window a panel draws in.
pub struct Window {
    _conn: Connection,
    queue: EventQueue<Inner>,
    st: Inner,
}

/// Two buffers of one size in one shared mapping: one shown, one drawn.
struct Bufs {
    map: *mut u8,
    len: usize,
    w: usize,
    h: usize,
    buf: [WlBuffer; 2],
    busy: [bool; 2],
}

impl Bufs {
    fn new(shm: &WlShm, qh: &QueueHandle<Inner>, w: usize, h: usize) -> io::Result<Bufs> {
        let one = w * h * 4;
        let len = one * 2;
        // SAFETY: a name and flags; a new fd or -1.
        let fd = unsafe { libc::memfd_create(c"lp-wayland".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::other(format!("memfd: {}", std::io::Error::last_os_error())));
        }
        // SAFETY: the fd was just made and is ours alone.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        // SAFETY: an fd we own and a length.
        if unsafe { libc::ftruncate(fd.as_raw_fd(), len as _) } < 0 {
            return Err(io::Error::other(format!("ftruncate: {}", std::io::Error::last_os_error())));
        }
        // SAFETY: a shared mapping of the whole of a file of `len` bytes.
        let map = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                0,
            )
        };
        if map == libc::MAP_FAILED {
            return Err(io::Error::other(format!("mmap: {}", std::io::Error::last_os_error())));
        }
        let pool = shm.create_pool(fd.as_fd(), len as i32, qh, ());
        let mk = |i: usize| {
            let (off, stride) = ((i * one) as i32, (w * 4) as i32);
            pool.create_buffer(off, w as i32, h as i32, stride, wl_shm::Format::Xrgb8888, qh, i)
        };
        let buf = [mk(0), mk(1)];
        pool.destroy(); // the buffers keep the memory
        Ok(Bufs { map: map.cast(), len, w, h, buf, busy: [false; 2] })
    }

    fn free(&self) -> Option<usize> {
        (0..2).find(|&i| !self.busy[i])
    }

    /// Buffer `i`, the same layout as `ui-kms`'s: XRGB8888, `w` to a row.
    fn surface(&mut self, i: usize) -> Surface<'_> {
        let n = self.w * self.h;
        // SAFETY: buffer i is n u32s at i*n inside the mapping, and the compositor isn't
        // reading it (not busy).
        let px = unsafe { std::slice::from_raw_parts_mut(self.map.cast::<u32>().add(i * n), n) };
        Surface { w: self.w, h: self.h, stride: self.w, px }
    }
}

impl Drop for Bufs {
    fn drop(&mut self) {
        for b in &self.buf {
            b.destroy();
        }
        // SAFETY: the mapping made in `new`, of `len` bytes.
        unsafe { libc::munmap(self.map.cast(), self.len) };
    }
}

struct Repeat {
    code: u16,
    next: Instant,
}

/// The smooth scrolling of one frame of pointer events. A wheel sends `axis` too, beside its
/// clicks, so it counts only from a finger or what's like one.
#[derive(Default)]
struct Smooth {
    finger: bool,
    clicks: bool,
    right: f64,
    down: f64,
    /// Scrolled, and not yet a whole pixel.
    rest: (f64, f64),
}

impl Smooth {
    /// The frame's end: the pixels to take the view right and down, if any.
    fn frame(&mut self) -> Option<(i32, i32)> {
        if self.finger && !self.clicks {
            self.rest.0 += self.right;
            self.rest.1 += self.down;
        }
        (self.finger, self.clicks, self.right, self.down) = (false, false, 0.0, 0.0);
        let (right, down) = (self.rest.0 as i32, self.rest.1 as i32);
        self.rest.0 -= f64::from(right);
        self.rest.1 -= f64::from(down);
        ((right, down) != (0, 0)).then_some((right, down))
    }
}

/// A scale of 1, as fractional-scale counts: in 120ths.
const ONE: u32 = 120;

/// `logical` of the compositor's units in pixels at `scale` 120ths, rounded as the protocol asks.
fn pixels(logical: usize, scale: u32) -> usize {
    ((logical as u64 * u64::from(scale) + u64::from(ONE / 2)) / u64::from(ONE)) as usize
}

// The dispatch state: wayland-client hands it to each object's events.
struct Inner {
    qh: QueueHandle<Inner>,
    shm: WlShm,
    surface: WlSurface,
    want_pointer: bool,
    keyboard: Option<WlKeyboard>,
    pointer: Option<WlPointer>,
    asked: (usize, usize),
    /// The window's size in the compositor's units.
    size: Option<(usize, usize)>,
    /// What a window needs to have the screen's own pixels, where the compositor has it.
    scaling: Option<(WpFractionalScaleManagerV1, WpViewporter)>,
    /// Set once they're asked for: the buffer is shown at the window's size.
    viewport: Option<WpViewport>,
    scale: u32,
    bufs: Option<Bufs>,
    frame_pending: bool,
    held: Held,
    repeat_rate: i32,
    repeat_delay: Duration,
    repeat: Option<Repeat>,
    /// Where the pointer is while it's over the window, and whether its arrow is hidden.
    cursor: Option<(i32, i32)>,
    hidden: bool,
    smooth: Smooth,
    events: Vec<Event>,
}

impl Inner {
    fn size_px(&self) -> Option<(usize, usize)> {
        self.size.map(|(w, h)| (pixels(w, self.scale), pixels(h, self.scale)))
    }

    fn rescale(&mut self, scale: u32) {
        if scale == 0 || scale == self.scale {
            return;
        }
        let by = |v: i32| (i64::from(v) * i64::from(scale) / i64::from(self.scale)) as i32;
        self.cursor = self.cursor.map(|(x, y)| (by(x), by(y)));
        self.scale = scale;
        self.events.push(Event::Resized);
    }

    fn key(&mut self, c: u16, state: State) {
        let k = self.held.key(c, state);
        self.events.push(Event::Key(k));
        match state {
            State::Press if !ui_keys::is_modifier(c) && self.repeat_rate > 0 => {
                self.repeat = Some(Repeat { code: c, next: Instant::now() + self.repeat_delay });
            }
            State::Release if self.repeat.as_ref().is_some_and(|r| r.code == c) => self.repeat = None,
            _ => {}
        }
    }

    fn repeats(&mut self) {
        let now = Instant::now();
        if let Some(r) = &mut self.repeat
            && now >= r.next
        {
            let c = r.code;
            r.next = now + Duration::from_secs(1) / self.repeat_rate.max(1) as u32;
            self.key(c, State::Repeat);
        }
    }
}

impl Window {
    /// Opens a window called `title` (its app id too). `pointer`: take the pointer, else keys
    /// only, as `ui-panel`'s option. An error when there's no compositor, or it lacks what's
    /// needed (`wl_compositor`, `wl_shm`, `xdg_wm_base`).
    pub fn open(title: &str, pointer: bool) -> io::Result<Window> {
        let conn = Connection::connect_to_env().map_err(|e| io::Error::other(format!("no Wayland: {e}")))?;
        let (globals, queue) = registry_queue_init::<Inner>(&conn).map_err(io::Error::other)?;
        let qh = queue.handle();
        let compositor: WlCompositor =
            globals.bind(&qh, 4..=6, ()).map_err(|e| io::Error::other(format!("wl_compositor: {e}")))?;
        let shm: WlShm =
            globals.bind(&qh, 1..=1, ()).map_err(|e| io::Error::other(format!("wl_shm: {e}")))?;
        let wm: XdgWmBase =
            globals.bind(&qh, 1..=5, ()).map_err(|e| io::Error::other(format!("xdg_wm_base: {e}")))?;
        // Up to 7: axis_discrete, which 8 replaces.
        if globals.bind::<WlSeat, _, _>(&qh, 5..=7, ()).is_err() {
            eprintln!("{title}: no seat: no keys or pointer");
        }
        let fractional = globals.bind::<WpFractionalScaleManagerV1, _, _>(&qh, 1..=1, ()).ok();
        let viewporter = globals.bind::<WpViewporter, _, _>(&qh, 1..=1, ()).ok();
        let surface = compositor.create_surface(&qh, ());
        let xs = wm.get_xdg_surface(&surface, &qh, ());
        let top = xs.get_toplevel(&qh, ());
        top.set_title(title.into());
        top.set_app_id(title.into());
        surface.commit();
        let st = Inner {
            qh,
            shm,
            surface,
            want_pointer: pointer,
            keyboard: None,
            pointer: None,
            asked: (0, 0),
            size: None,
            scaling: fractional.zip(viewporter),
            viewport: None,
            scale: ONE,
            bufs: None,
            frame_pending: false,
            held: Held::default(),
            repeat_rate: 0,
            repeat_delay: Duration::from_millis(600),
            repeat: None,
            cursor: None,
            hidden: false,
            smooth: Smooth::default(),
            events: Vec::new(),
        };
        Ok(Window { _conn: conn, queue, st })
    }

    /// Waits up to `timeout` (less if a key's repeat is due) for the compositor or any of
    /// `others`, whose `revents` it fills in as `poll` does, and gives what happened.
    pub fn poll(&mut self, others: &mut [libc::pollfd], timeout: Duration) -> io::Result<Vec<Event>> {
        let err = |e: &dyn std::fmt::Display| io::Error::other(e.to_string());
        self.queue.dispatch_pending(&mut self.st).map_err(|e| err(&e))?;
        self.queue.flush().map_err(|e| err(&e))?;
        let mut wait = timeout;
        if let Some(r) = &self.st.repeat {
            wait = wait.min(r.next.saturating_duration_since(Instant::now()));
        }
        // Something already waiting is given at once.
        if !self.st.events.is_empty() {
            wait = Duration::ZERO;
        }
        if let Some(guard) = self.queue.prepare_read() {
            let mut fds = Vec::with_capacity(others.len() + 1);
            fds.push(libc::pollfd {
                fd: guard.connection_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            fds.extend(others.iter().map(|p| libc::pollfd { revents: 0, ..*p }));
            // SAFETY: a vector of pollfds of its own length.
            unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, wait.as_millis() as i32) };
            for (o, p) in others.iter_mut().zip(&fds[1..]) {
                o.revents = p.revents;
            }
            if fds[0].revents & libc::POLLIN != 0 {
                guard.read().map_err(|e| err(&e))?;
            }
        }
        self.queue.dispatch_pending(&mut self.st).map_err(|e| err(&e))?;
        self.st.repeats();
        Ok(std::mem::take(&mut self.st.events))
    }

    /// The window's size in pixels, once the compositor has said it: the screen's own after
    /// [`own_pixels`](Self::own_pixels), else what a scaled output stretches.
    pub fn size(&self) -> Option<(usize, usize)> {
        self.st.size_px()
    }

    /// Asks for the screen's own pixels on a scaled output, for a caller that sizes what it draws
    /// by [`scale`](Self::scale). Nothing changes where the compositor can't say (no
    /// fractional-scale or viewporter). Once is enough.
    pub fn own_pixels(&mut self) {
        let st = &mut self.st;
        if st.viewport.is_none()
            && let Some((fractional, viewporter)) = &st.scaling
        {
            fractional.get_fractional_scale(&st.surface, &st.qh, ());
            st.viewport = Some(viewporter.get_viewport(&st.surface, &st.qh, ()));
        }
    }

    /// The output's scale the window's pixels are at: 1 until the compositor says otherwise,
    /// which it can do at any time, with [`Event::Resized`].
    pub fn scale(&self) -> f32 {
        self.st.scale as f32 / ONE as f32
    }

    /// Where the pointer is in the window, while it's over it and not hidden.
    pub fn cursor(&self) -> Option<(i32, i32)> {
        self.st.cursor.filter(|_| !self.st.hidden)
    }

    /// Hides the cursor until the pointer next moves, as typing does on the console.
    /// Clicks and scrolling are still heard, where it was.
    pub fn hide_cursor(&mut self) {
        self.st.hidden = true;
    }

    /// Whether a frame can be shown now: the size known, the last frame taken, a buffer free.
    pub fn ready(&self) -> bool {
        let st = &self.st;
        let Some(size) = st.size_px() else { return false };
        !st.frame_pending && st.bufs.as_ref().is_none_or(|b| (b.w, b.h) != size || b.free().is_some())
    }

    /// Shows `frame`, the window's size, with the cursor's arrow on top at `cursor_px` a pixel
    /// (as the console's loop draws it). False when it isn't [`ready`](Self::ready) or `frame`
    /// is another size, and nothing was shown.
    pub fn present(&mut self, frame: &Surface, cursor_px: i32) -> io::Result<bool> {
        if !self.ready() {
            return Ok(false);
        }
        let st = &mut self.st;
        let (w, h) = st.size_px().unwrap();
        if (frame.w, frame.h) != (w, h) {
            return Ok(false);
        }
        if st.bufs.as_ref().is_none_or(|b| (b.w, b.h) != (w, h)) {
            st.bufs = None;
            st.bufs = Some(Bufs::new(&st.shm, &st.qh, w, h)?);
        }
        let b = st.bufs.as_mut().unwrap();
        let i = b.free().unwrap();
        let mut sf = b.surface(i);
        sf.copy_from(frame);
        if let Some((x, y)) = st.cursor.filter(|_| !st.hidden) {
            ui_paint::cursor(&mut sf, x, y, cursor_px);
        }
        b.busy[i] = true;
        if let (Some(viewport), Some((w, h))) = (&st.viewport, st.size) {
            viewport.set_destination(w as i32, h as i32);
        }
        st.surface.attach(Some(&b.buf[i]), 0, 0);
        st.surface.damage_buffer(0, 0, w as i32, h as i32);
        st.surface.frame(&st.qh, ());
        st.surface.commit();
        st.frame_pending = true;
        Ok(true)
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Inner {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as wayland_client::Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Inner: ignore WlCompositor);
delegate_noop!(Inner: ignore WlShm);
delegate_noop!(Inner: ignore WlShmPool);
delegate_noop!(Inner: ignore WlSurface);
delegate_noop!(Inner: ignore WpFractionalScaleManagerV1);
delegate_noop!(Inner: ignore WpViewporter);
delegate_noop!(Inner: ignore WpViewport);

impl Dispatch<WpFractionalScaleV1, ()> for Inner {
    fn event(
        st: &mut Self,
        _: &WpFractionalScaleV1,
        e: wp_fractional_scale_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = e {
            st.rescale(scale);
        }
    }
}

impl Dispatch<WlBuffer, usize> for Inner {
    fn event(
        st: &mut Self,
        _: &WlBuffer,
        e: wl_buffer::Event,
        i: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = e
            && let Some(b) = &mut st.bufs
        {
            b.busy[*i] = false;
        }
    }
}

impl Dispatch<WlCallback, ()> for Inner {
    fn event(
        st: &mut Self,
        _: &WlCallback,
        e: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = e {
            st.frame_pending = false;
        }
    }
}

impl Dispatch<XdgWmBase, ()> for Inner {
    fn event(
        _: &mut Self,
        wm: &XdgWmBase,
        e: xdg_wm_base::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = e {
            wm.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, ()> for Inner {
    fn event(
        st: &mut Self,
        xs: &XdgSurface,
        e: xdg_surface::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = e {
            xs.ack_configure(serial);
            let (w, h) = st.asked;
            // No size asked: the window's own choice, a 16:9 that fits most screens.
            let size = if w == 0 || h == 0 { (1280, 720) } else { (w, h) };
            if st.size != Some(size) {
                st.size = Some(size);
            }
            // A configure wants a buffer committed, frame callback or not.
            st.frame_pending = false;
            st.events.push(Event::Resized);
        }
    }
}

impl Dispatch<XdgToplevel, ()> for Inner {
    fn event(
        st: &mut Self,
        _: &XdgToplevel,
        e: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            xdg_toplevel::Event::Configure { width, height, .. } => {
                st.asked = (width.max(0) as usize, height.max(0) as usize);
            }
            xdg_toplevel::Event::Close => st.events.push(Event::Closed),
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, ()> for Inner {
    fn event(
        st: &mut Self,
        seat: &WlSeat,
        e: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        // The last keyboard or pointer unplugged takes the capability away, and the objects with
        // it: let go of them, and ask again when one's plugged in. Without this a keyboard
        // plugged in later is never heard (found by sway-try's test).
        let wl_seat::Event::Capabilities { capabilities: WEnum::Value(c) } = e else { return };
        let has_kb = c.contains(wl_seat::Capability::Keyboard);
        if has_kb && st.keyboard.is_none() {
            st.keyboard = Some(seat.get_keyboard(qh, ()));
            st.events.push(Event::Plugged("keyboard plugged in".into()));
        } else if !has_kb && let Some(k) = st.keyboard.take() {
            k.release();
            st.held.clear();
            st.repeat = None;
        }
        let has_ptr = c.contains(wl_seat::Capability::Pointer) && st.want_pointer;
        if has_ptr && st.pointer.is_none() {
            st.pointer = Some(seat.get_pointer(qh, ()));
        } else if !has_ptr && let Some(p) = st.pointer.take() {
            p.release();
            st.cursor = None;
        }
    }
}

impl Dispatch<WlKeyboard, ()> for Inner {
    fn event(
        st: &mut Self,
        _: &WlKeyboard,
        e: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            // The keymap is xkb's; the codes are evdev's, which is what ui-keys reads. Dropped.
            wl_keyboard::Event::Keymap { fd, .. } => drop(fd),
            // Keys already down count as held, as on the console.
            wl_keyboard::Event::Enter { keys, .. } => {
                st.held.clear();
                for c in keys.as_chunks::<4>().0.iter().map(|b| u32::from_ne_bytes(*b)) {
                    st.held.set(c.min(u16::MAX as u32) as u16, true);
                }
            }
            wl_keyboard::Event::Leave { .. } => {
                st.held.clear();
                st.repeat = None;
            }
            wl_keyboard::Event::Key { key, state, .. } => {
                let s = match state {
                    WEnum::Value(wl_keyboard::KeyState::Pressed) => State::Press,
                    _ => State::Release,
                };
                if let Ok(c) = u16::try_from(key) {
                    st.key(c, s);
                }
            }
            wl_keyboard::Event::RepeatInfo { rate, delay } => {
                st.repeat_rate = rate;
                st.repeat_delay = Duration::from_millis(delay.max(0) as u64);
            }
            _ => {}
        }
    }
}

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;

impl Dispatch<WlPointer, ()> for Inner {
    fn event(
        st: &mut Self,
        ptr: &WlPointer,
        e: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // Positions come in the compositor's units.
        let k = f64::from(st.scale) / f64::from(ONE);
        let at = |sx: f64, sy: f64| ((sx * k).floor() as i32, (sy * k).floor() as i32);
        let moved = |st: &mut Self, x: i32, y: i32| {
            st.cursor = Some((x, y));
            st.hidden = false;
            st.events.push(Event::Pointer(Pointer::Move { x, y }));
        };
        match e {
            wl_pointer::Event::Enter { serial, surface_x, surface_y, .. } => {
                // No cursor of the compositor's: the caller draws ui-paint's, as on the console.
                ptr.set_cursor(serial, None, 0, 0);
                let (x, y) = at(surface_x, surface_y);
                moved(st, x, y);
            }
            wl_pointer::Event::Leave { .. } => st.cursor = None,
            wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                let (x, y) = at(surface_x, surface_y);
                moved(st, x, y);
            }
            wl_pointer::Event::Button { button, state, .. } => {
                let Some((x, y)) = st.cursor else { return };
                let button = match button {
                    BTN_LEFT => Button::Left,
                    BTN_RIGHT => Button::Right,
                    BTN_MIDDLE => Button::Middle,
                    _ => return,
                };
                let p = match state {
                    WEnum::Value(wl_pointer::ButtonState::Pressed) => Pointer::Press { x, y, button },
                    _ => Pointer::Release { x, y, button },
                };
                st.events.push(Event::Pointer(p));
            }
            // A wheel's clicks; Wayland's down is positive, a `Wheel`'s up.
            wl_pointer::Event::AxisDiscrete { axis, discrete } => {
                st.smooth.clicks = true;
                let Some((x, y)) = st.cursor else { return };
                if axis == WEnum::Value(wl_pointer::Axis::VerticalScroll) {
                    st.events.push(Event::Pointer(Pointer::Wheel { x, y, notches: -discrete }));
                }
            }
            // The rest of a frame comes in no set order, so it's weighed at its end.
            wl_pointer::Event::AxisSource { axis_source: WEnum::Value(source) } => {
                use wl_pointer::AxisSource::{Continuous, Finger};
                st.smooth.finger = matches!(source, Finger | Continuous);
            }
            wl_pointer::Event::Axis { axis: WEnum::Value(axis), value, .. } => match axis {
                wl_pointer::Axis::VerticalScroll => st.smooth.down += value * k,
                wl_pointer::Axis::HorizontalScroll => st.smooth.right += value * k,
                _ => {}
            },
            wl_pointer::Event::Frame => {
                if let Some((right, down)) = st.smooth.frame()
                    && let Some((x, y)) = st.cursor
                {
                    st.events.push(Event::Pointer(Pointer::Scroll { x, y, right, down }));
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scaled_size_is_rounded_as_the_protocol_asks() {
        assert_eq!((pixels(1280, ONE), pixels(1280, 180), pixels(720, 180)), (1280, 1920, 1080));
        // 1279.5, 1598.75 and 1066.25.
        assert_eq!((pixels(853, 180), pixels(1279, 150), pixels(853, 150)), (1280, 1599, 1066));
    }

    fn frame(s: &mut Smooth, finger: bool, clicks: bool, down: f64) -> Option<(i32, i32)> {
        (s.finger, s.clicks, s.down) = (finger, clicks, down);
        s.frame()
    }

    #[test]
    fn a_fingers_scrolling_adds_up_to_whole_pixels() {
        let mut s = Smooth::default();
        assert_eq!(frame(&mut s, true, false, 0.75), None);
        assert_eq!(frame(&mut s, true, false, 0.75), Some((0, 1)));
        assert_eq!(frame(&mut s, true, false, -10.5), Some((0, -10)));
    }

    #[test]
    fn a_wheels_axis_beside_its_clicks_is_not_scrolled_twice() {
        let mut s = Smooth::default();
        assert_eq!(frame(&mut s, false, true, 15.0), None);
        // Nor what says nothing of where it came from.
        assert_eq!(frame(&mut s, false, false, 15.0), None);
    }
}
