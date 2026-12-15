//! The pointers: mice, touchpads, touchscreens, and the absolute pointers of a tablet or a
//! virtual machine, read from evdev like the keys, as one position on the screen.
//!
//! A mouse moves it by its counts, a touchpad by the finger's travel (a tap clicks, two fingers
//! scroll), a touchscreen puts it where it's touched. The program draws the pointer itself (nothing else
//! will, without a display server): [`Pointers::cursor`] says where, and whether to, which a
//! touchscreen's touch turns off and a mouse turns on again.

use crate::{bits, grab, has, is_keyboard, name, open_all, open_one, read_events};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_REL: u16 = 0x02;
const EV_ABS: u16 = 0x03;
const SYN_REPORT: u16 = 0;
const REL_X: u16 = 0;
const REL_Y: u16 = 1;
const REL_WHEEL: u16 = 8;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;
const BTN_MIDDLE: u16 = 0x112;
const BTN_TOOL_FINGER: u16 = 0x145;
const BTN_TOUCH: u16 = 0x14a;
const BTN_TOOL_DOUBLETAP: u16 = 0x14d;
const BTN_TOOL_TRIPLETAP: u16 = 0x14e;
const INPUT_PROP_POINTER: usize = 0;
const INPUT_PROP_DIRECT: usize = 1;

/// A touch shorter than this, that hardly moved, is a tap: a click.
const TAP: Duration = Duration::from_millis(180);
/// What two fingers scroll, of what one would move the cursor.
const SCROLL: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// What the pointer did, at (x, y) in screen pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pointer {
    Move {
        x: i32,
        y: i32,
    },
    Press {
        x: i32,
        y: i32,
        button: Button,
    },
    Release {
        x: i32,
        y: i32,
        button: Button,
    },
    /// How far the cursor was asked to move, in screen pixels (right and down positive), before
    /// the screen's edge held it. Sent ahead of the [`Pointer::Move`] it goes with, and when the
    /// cursor is held at an edge, with no `Move` at all: a control held by the pointer is turned
    /// by this, and goes on turning there. From a mouse and a touchpad's one finger; a
    /// touchscreen or an absolute pointer has no such travel, and sends none.
    Motion {
        dx: f32,
        dy: f32,
    },
    /// A wheel's notches: up positive.
    Wheel {
        x: i32,
        y: i32,
        notches: i32,
    },
    /// Two fingers' travel on a touchpad: the pixels to take the view right and down (left and
    /// up are negative), the cursor staying at (x, y). Fingers moving down take the view down,
    /// as without "natural scrolling"; a window gets it the way the compositor is set.
    Scroll {
        x: i32,
        y: i32,
        right: i32,
        down: i32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerKind {
    Mouse,
    Touchpad,
    Touchscreen,
    /// A tablet, or a virtual machine's pointer: absolute, with a cursor.
    Absolute,
}

#[derive(Clone, Copy, Default)]
struct Axis {
    min: i32,
    max: i32,
    /// Where it was when the device was opened.
    at: i32,
}

impl Axis {
    fn of(fd: RawFd, abs: u16) -> Axis {
        // struct input_absinfo: value, minimum, maximum, fuzz, flat, resolution.
        let mut a = [0i32; 6];
        // EVIOCGABS(abs)
        // SAFETY: the kernel writes the 24 bytes of an input_absinfo.
        unsafe { libc::ioctl(fd, crate::ior(0x40 + abs as u64, 24) as _, a.as_mut_ptr()) };
        Axis { min: a[1], max: a[2], at: a[0] }
    }
    fn range(&self) -> f32 {
        (self.max - self.min).max(1) as f32
    }
    /// `v` along `len` pixels.
    fn map(&self, v: i32, len: usize) -> f32 {
        (v - self.min) as f32 / self.range() * (len.saturating_sub(1)) as f32
    }
}

struct Device {
    file: File,
    path: PathBuf,
    kind: PointerKind,
    grabbed: bool,
    ax: Axis,
    ay: Axis,
    // Since the last report:
    dx: i32,
    dy: i32,
    wheel: i32,
    abs: (Option<i32>, Option<i32>),
    buttons: Vec<(Button, bool)>,
    touch: Option<bool>,
    // A touchpad's finger, the oldest down, and whether the number down has just changed, which
    // may make it another finger.
    pos: (i32, i32),
    recount: bool,
    // Two fingers down now, and what they've scrolled that isn't yet a whole pixel.
    pair: bool,
    rest: (f32, f32),
    // A touch under way: where it was last, when it began, how far it went (pixels), and
    // whether two fingers were ever down.
    last: Option<(i32, i32)>,
    began: Option<Instant>,
    travel: f32,
    two: bool,
}

/// Every pointer plugged in when opened, and those [`Pointers::add`]ed since, as one position
/// on a screen of `w` × `h`.
pub struct Pointers {
    devs: Vec<Device>,
    w: usize,
    h: usize,
    x: f32,
    y: f32,
    show: bool,
    want: bool,
}

fn classify(fd: RawFd) -> Option<PointerKind> {
    if is_keyboard(fd) {
        return None;
    }
    let ev = bits(fd, 0x20);
    let rel = bits(fd, 0x20 + EV_REL as u64);
    let abs = bits(fd, 0x20 + EV_ABS as u64);
    let key = bits(fd, 0x20 + EV_KEY as u64);
    // EVIOCGPROP(len)
    let prop = bits(fd, 0x09);
    let k = |c: u16| has(&key, c as usize);
    if has(&ev, EV_REL as usize) && has(&rel, REL_X as usize) && has(&rel, REL_Y as usize) && k(BTN_LEFT) {
        return Some(PointerKind::Mouse);
    }
    if !(has(&ev, EV_ABS as usize) && has(&abs, ABS_X as usize) && has(&abs, ABS_Y as usize)) {
        return None;
    }
    if has(&prop, INPUT_PROP_DIRECT) || (k(BTN_TOUCH) && !k(BTN_TOOL_FINGER) && !k(BTN_LEFT)) {
        Some(PointerKind::Touchscreen)
    } else if k(BTN_TOOL_FINGER) || has(&prop, INPUT_PROP_POINTER) {
        Some(PointerKind::Touchpad)
    } else if k(BTN_LEFT) || k(BTN_TOUCH) {
        Some(PointerKind::Absolute)
    } else {
        None // a joystick, an accelerometer
    }
}

impl Device {
    fn new(path: PathBuf, file: File, grab_it: bool) -> Option<Device> {
        let fd = file.as_raw_fd();
        let kind = classify(fd)?;
        let (ax, ay) = if kind == PointerKind::Mouse {
            (Axis::default(), Axis::default())
        } else {
            (Axis::of(fd, ABS_X), Axis::of(fd, ABS_Y))
        };
        let grabbed = grab_it && grab(fd, true);
        Some(Device { grabbed, ..Device::unread(path, file, kind, ax, ay) })
    }

    /// A device with nothing read from it yet.
    fn unread(path: PathBuf, file: File, kind: PointerKind, ax: Axis, ay: Axis) -> Device {
        Device {
            file,
            path,
            kind,
            grabbed: false,
            ax,
            ay,
            dx: 0,
            dy: 0,
            wheel: 0,
            abs: (None, None),
            buttons: Vec::new(),
            touch: None,
            pos: (ax.at, ay.at),
            recount: false,
            pair: false,
            rest: (0.0, 0.0),
            last: None,
            began: None,
            travel: 0.0,
            two: false,
        }
    }
}

fn button(c: u16) -> Option<Button> {
    match c {
        BTN_LEFT => Some(Button::Left),
        BTN_RIGHT => Some(Button::Right),
        BTN_MIDDLE => Some(Button::Middle),
        _ => None,
    }
}

impl Pointers {
    /// Opens every pointer, for a screen of `w` × `h`; `grab` takes them for this program alone.
    /// None at all is no error: a panel may have only keys.
    pub fn open(grab_them: bool, w: usize, h: usize) -> io::Result<Pointers> {
        let (all, _) = open_all()?;
        let devs = all.into_iter().filter_map(|(path, file)| Device::new(path, file, grab_them)).collect();
        let (x, y) = (w as f32 / 2.0, h as f32 / 2.0);
        Ok(Pointers { devs, w, h, x, y, show: false, want: grab_them })
    }

    /// The screen is now `w` × `h`: the pointer is kept on it.
    pub fn resize(&mut self, w: usize, h: usize) {
        (self.w, self.h) = (w, h);
        self.clamp();
    }

    /// Takes the device at `path` if it's a pointer not already held, grabbed as the others
    /// are: what it was taken for, and its name. As [`crate::Keyboards::add`].
    pub fn add(&mut self, path: &std::path::Path) -> Option<(PointerKind, String)> {
        if self.devs.iter().any(|d| d.path == path) {
            return None;
        }
        let d = Device::new(path.to_path_buf(), open_one(path).ok()?, self.want)?;
        let got = (d.kind, name(d.file.as_raw_fd()));
        self.devs.push(d);
        Some(got)
    }

    pub fn is_empty(&self) -> bool {
        self.devs.is_empty()
    }

    /// The devices, for poll.
    pub fn fds(&self) -> Vec<RawFd> {
        self.devs.iter().map(|d| d.file.as_raw_fd()).collect()
    }

    /// The devices read, what each was taken for, and whether it's grabbed.
    pub fn devices(&self) -> Vec<(PathBuf, PointerKind, bool)> {
        self.devs.iter().map(|d| (d.path.clone(), d.kind, d.grabbed)).collect()
    }

    /// As [`crate::Keyboards::set_grab`].
    pub fn set_grab(&mut self, on: bool) {
        self.want = on;
        for d in &mut self.devs {
            if d.grabbed != on {
                d.grabbed = grab(d.file.as_raw_fd(), on) && on;
            }
        }
    }

    /// Where the pointer is, when it should be drawn: after a mouse, a touchpad or a tablet
    /// moved it, not after a touchscreen was touched.
    pub fn cursor(&self) -> Option<(i32, i32)> {
        self.show.then_some((self.x as i32, self.y as i32))
    }

    /// Hides the cursor until the pointer moves again (the keys were used, say).
    pub fn hide(&mut self) {
        self.show = false;
    }

    fn at(&self) -> (i32, i32) {
        (self.x as i32, self.y as i32)
    }

    fn clamp(&mut self) {
        self.x = self.x.clamp(0.0, self.w.saturating_sub(1) as f32);
        self.y = self.y.clamp(0.0, self.h.saturating_sub(1) as f32);
    }

    /// Everything the pointers did since the last call, without blocking. A device unplugged
    /// is dropped.
    pub fn read(&mut self) -> Vec<Pointer> {
        let mut out = Vec::new();
        let mut devs = std::mem::take(&mut self.devs);
        devs.retain_mut(|d| {
            let mut evs = Vec::new();
            let ok = read_events(&mut d.file, &mut evs).is_ok();
            for (kind, c, v) in evs {
                self.event(d, kind, c, v, &mut out);
            }
            ok
        });
        self.devs = devs;
        out
    }

    /// One event of a device's: noted, until the report that ends its set.
    fn event(&mut self, d: &mut Device, kind: u16, c: u16, v: i32, out: &mut Vec<Pointer>) {
        match (kind, c) {
            (EV_REL, REL_X) => d.dx += v,
            (EV_REL, REL_Y) => d.dy += v,
            (EV_REL, REL_WHEEL) => d.wheel += v,
            (EV_ABS, ABS_X) => {
                d.abs.0 = Some(v);
                d.pos.0 = v;
            }
            (EV_ABS, ABS_Y) => {
                d.abs.1 = Some(v);
                d.pos.1 = v;
            }
            (EV_KEY, BTN_TOUCH) => d.touch = Some(v != 0),
            (EV_KEY, BTN_TOOL_FINGER | BTN_TOOL_TRIPLETAP) => d.recount = true,
            (EV_KEY, BTN_TOOL_DOUBLETAP) => {
                d.recount = true;
                d.pair = v != 0;
                d.two |= d.pair;
            }
            (EV_KEY, c) => {
                if let Some(b) = button(c) {
                    d.buttons.push((b, v != 0));
                }
            }
            (EV_SYN, SYN_REPORT) => self.report(d, out),
            _ => {}
        }
    }

    /// One device's report, its changes since the last, as what the pointer did.
    fn report(&mut self, d: &mut Device, out: &mut Vec<Pointer>) {
        let before = self.at();
        let mut moved = (0.0f32, 0.0f32);
        match d.kind {
            PointerKind::Mouse => {
                if d.dx != 0 || d.dy != 0 {
                    // A little acceleration, so a small screen and a big one both cross easily.
                    let (dx, dy) = (d.dx as f32, d.dy as f32);
                    let speed = (dx * dx + dy * dy).sqrt();
                    let k =
                        (1.0 + (speed - 4.0).max(0.0) * 0.08).min(3.0) * (self.w as f32 / 1920.0).max(0.6);
                    moved = (dx * k, dy * k);
                    self.x += moved.0;
                    self.y += moved.1;
                    self.show = true;
                }
            }
            PointerKind::Touchpad => {
                if d.touch == Some(true) {
                    d.began = Some(Instant::now());
                    d.travel = 0.0;
                    // Both fingers may land in one report.
                    d.two = d.pair;
                }
                // The pad gives one finger's place. Another finger's may be far off.
                if d.touch == Some(true) || d.recount {
                    d.last = None;
                    d.rest = (0.0, 0.0);
                }
                if d.began.is_some() {
                    let (nx, ny) = d.pos;
                    if let Some((lx, ly)) = d.last {
                        // The pad's width across about 1.2 screens, the same scale both ways.
                        let k = self.w as f32 * 1.2 / d.ax.range();
                        let (mx, my) = ((nx - lx) as f32 * k, (ny - ly) as f32 * k);
                        if d.pair {
                            d.rest.0 += mx * SCROLL;
                            d.rest.1 += my * SCROLL;
                        } else {
                            moved = (mx, my);
                            self.x += mx;
                            self.y += my;
                        }
                        d.travel += mx.abs() + my.abs();
                    }
                    d.last = Some((nx, ny));
                    self.show |= !d.pair;
                }
                if d.touch == Some(false) {
                    if let Some(t) = d.began.take()
                        && t.elapsed() < TAP
                        && d.travel < 12.0
                    {
                        let b = if d.two { Button::Right } else { Button::Left };
                        let (x, y) = before;
                        out.push(Pointer::Press { x, y, button: b });
                        out.push(Pointer::Release { x, y, button: b });
                    }
                    d.last = None;
                }
            }
            PointerKind::Touchscreen | PointerKind::Absolute => {
                if let Some(v) = d.abs.0 {
                    self.x = d.ax.map(v, self.w);
                }
                if let Some(v) = d.abs.1 {
                    self.y = d.ay.map(v, self.h);
                }
                self.show = d.kind == PointerKind::Absolute;
                if d.kind == PointerKind::Touchscreen
                    && let Some(t) = d.touch
                {
                    // A touch is the left button, where the finger is (the move first).
                    d.buttons.insert(0, (Button::Left, t));
                }
            }
        }
        self.clamp();
        let (x, y) = self.at();
        if moved != (0.0, 0.0) {
            out.push(Pointer::Motion { dx: moved.0, dy: moved.1 });
        }
        if (x, y) != before {
            out.push(Pointer::Move { x, y });
        }
        for (button, down) in d.buttons.drain(..) {
            out.push(if down { Pointer::Press { x, y, button } } else { Pointer::Release { x, y, button } });
        }
        if d.wheel != 0 {
            out.push(Pointer::Wheel { x, y, notches: d.wheel });
        }
        let (right, down) = (d.rest.0 as i32, d.rest.1 as i32);
        if (right, down) != (0, 0) {
            d.rest.0 -= right as f32;
            d.rest.1 -= down as f32;
            out.push(Pointer::Scroll { x, y, right, down });
        }
        d.dx = 0;
        d.dy = 0;
        d.wheel = 0;
        d.abs = (None, None);
        d.touch = None;
        d.recount = false;
    }
}

impl Drop for Pointers {
    fn drop(&mut self) {
        for d in self.devs.iter().filter(|d| d.grabbed) {
            grab(d.file.as_raw_fd(), false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_axis_maps_onto_the_screen() {
        let a = Axis { min: 0, max: 32767, at: 0 };
        assert_eq!(a.map(0, 1920), 0.0);
        assert_eq!(a.map(32767, 1920), 1919.0);
        let a = Axis { min: 100, max: 100, at: 100 };
        assert!(a.map(100, 800).is_finite());
    }

    #[test]
    fn a_smaller_screen_keeps_the_pointer_on_it() {
        let mut all = Pad::new().all;
        all.resize(400, 1200);
        assert_eq!((all.x, all.y), (399.0, 400.0));
        all.resize(1920, 100);
        assert_eq!((all.x, all.y), (399.0, 99.0));
    }

    /// A touchpad 1000 units each way on a screen 1000 wide, so a unit moves the cursor 1.2
    /// pixels and two fingers scroll 0.6.
    struct Pad {
        all: Pointers,
        dev: Device,
    }

    impl Pad {
        fn new() -> Pad {
            let all =
                Pointers { devs: Vec::new(), w: 1000, h: 800, x: 500.0, y: 400.0, show: false, want: false };
            let axis = Axis { min: 0, max: 1000, at: 500 };
            let file = File::open("/dev/null").unwrap();
            let dev = Device::unread(PathBuf::new(), file, PointerKind::Touchpad, axis, axis);
            Pad { all, dev }
        }

        /// One report, as the kernel sends it: the keys that changed, then where the finger is.
        fn report(&mut self, keys: &[(u16, i32)], at: (i32, i32)) -> Vec<Pointer> {
            let mut out = Vec::new();
            for &(c, v) in keys {
                self.all.event(&mut self.dev, EV_KEY, c, v, &mut out);
            }
            self.all.event(&mut self.dev, EV_ABS, ABS_X, at.0, &mut out);
            self.all.event(&mut self.dev, EV_ABS, ABS_Y, at.1, &mut out);
            self.all.event(&mut self.dev, EV_SYN, SYN_REPORT, 0, &mut out);
            out
        }
    }

    const ONE_DOWN: [(u16, i32); 2] = [(BTN_TOUCH, 1), (BTN_TOOL_FINGER, 1)];
    const ONE_UP: [(u16, i32); 2] = [(BTN_TOUCH, 0), (BTN_TOOL_FINGER, 0)];
    const TWO_DOWN: [(u16, i32); 2] = [(BTN_TOUCH, 1), (BTN_TOOL_DOUBLETAP, 1)];
    const TWO_UP: [(u16, i32); 2] = [(BTN_TOUCH, 0), (BTN_TOOL_DOUBLETAP, 0)];

    fn scrolled(events: &[Pointer]) -> (i32, i32) {
        events.iter().fold((0, 0), |sum, e| match e {
            Pointer::Scroll { right, down, .. } => (sum.0 + right, sum.1 + down),
            _ => sum,
        })
    }

    #[test]
    fn one_finger_moves_the_cursor() {
        let mut p = Pad::new();
        assert_eq!(p.report(&ONE_DOWN, (100, 100)), []);
        assert_eq!(
            p.report(&[], (110, 120)),
            [Pointer::Motion { dx: 12.0, dy: 24.0 }, Pointer::Move { x: 512, y: 424 }]
        );
    }

    #[test]
    fn two_fingers_scroll_and_leave_the_cursor() {
        let mut p = Pad::new();
        assert_eq!(p.report(&TWO_DOWN, (100, 100)), []);
        assert_eq!(p.report(&[], (150, 200)), [Pointer::Scroll { x: 500, y: 400, right: 30, down: 60 }]);
        assert_eq!(p.report(&[], (150, 100)), [Pointer::Scroll { x: 500, y: 400, right: 0, down: -60 }]);
        assert_eq!(p.report(&TWO_UP, (150, 100)), [], "and lifting isn't a click");
    }

    #[test]
    fn small_steps_add_up() {
        let mut p = Pad::new();
        p.report(&TWO_DOWN, (100, 100));
        let all: Vec<Pointer> = (1..=100).flat_map(|i| p.report(&[], (100, 100 + i))).collect();
        let (right, down) = scrolled(&all);
        assert!(right == 0 && (59..=60).contains(&down), "{right} {down}");
    }

    #[test]
    fn two_fingers_landing_together_and_lifting_at_once_is_a_right_click() {
        let mut p = Pad::new();
        p.report(&TWO_DOWN, (100, 100));
        let out = p.report(&TWO_UP, (100, 100));
        let button = Button::Right;
        assert_eq!(
            out,
            [Pointer::Press { x: 500, y: 400, button }, Pointer::Release { x: 500, y: 400, button }]
        );
    }

    #[test]
    fn a_change_of_fingers_jumps_nothing() {
        let mut p = Pad::new();
        p.report(&ONE_DOWN, (100, 100));
        // A second lands: the first is still the one reported.
        assert_eq!(p.report(&[(BTN_TOOL_FINGER, 0), (BTN_TOOL_DOUBLETAP, 1)], (100, 100)), []);
        assert_eq!(scrolled(&p.report(&[], (100, 200))), (0, 60));
        // The first lifts, and the place given is the other's, far off.
        let left = [(BTN_TOOL_DOUBLETAP, 0), (BTN_TOOL_FINGER, 1)];
        assert_eq!(p.report(&left, (900, 900)), []);
        assert_eq!(
            p.report(&[], (910, 900)),
            [Pointer::Motion { dx: 12.0, dy: 0.0 }, Pointer::Move { x: 512, y: 400 }]
        );
        assert_eq!(p.report(&ONE_UP, (910, 900)), []);
        // Down again where one axis is as it was, which the kernel doesn't send again.
        p.report(&ONE_DOWN, (910, 300));
        assert_eq!(
            p.report(&[], (910, 310)),
            [Pointer::Motion { dx: 0.0, dy: 12.0 }, Pointer::Move { x: 512, y: 412 }]
        );
    }

    /// A mouse on a screen 1000 × 800, the cursor at its top left corner.
    fn mouse_at_the_corner() -> (Pointers, Device) {
        let all = Pointers { devs: Vec::new(), w: 1000, h: 800, x: 0.0, y: 0.0, show: false, want: false };
        let file = File::open("/dev/null").unwrap();
        let dev = Device::unread(PathBuf::new(), file, PointerKind::Mouse, Axis::default(), Axis::default());
        (all, dev)
    }

    fn rel(all: &mut Pointers, dev: &mut Device, dx: i32, dy: i32) -> Vec<Pointer> {
        let mut out = Vec::new();
        all.event(dev, EV_REL, REL_X, dx, &mut out);
        all.event(dev, EV_REL, REL_Y, dy, &mut out);
        all.event(dev, EV_SYN, SYN_REPORT, 0, &mut out);
        out
    }

    #[test]
    fn a_mouse_held_at_the_edge_still_says_how_far_it_went() {
        let (mut all, mut dev) = mouse_at_the_corner();
        // Up and left of the corner: the cursor can't move, and no `Move` is sent, but the hand did.
        let out = rel(&mut all, &mut dev, -3, -2);
        assert_eq!((all.x, all.y), (0.0, 0.0));
        assert!(matches!(out.as_slice(), [Pointer::Motion { dx, dy }] if *dx < 0.0 && *dy < 0.0), "{out:?}");
    }

    #[test]
    fn a_mouse_says_its_travel_ahead_of_the_move_it_makes() {
        let (mut all, mut dev) = mouse_at_the_corner();
        let out = rel(&mut all, &mut dev, 3, 2);
        let [Pointer::Motion { dx, dy }, Pointer::Move { x, y }] = out.as_slice() else { panic!("{out:?}") };
        // The cursor went where the travel says, to the pixel.
        assert_eq!((*x, *y), (*dx as i32, *dy as i32));
        // And a report that moved nothing says nothing.
        assert_eq!(rel(&mut all, &mut dev, 0, 0), []);
    }

    #[test]
    fn two_fingers_and_a_touch_have_no_motion() {
        let mut p = Pad::new();
        p.report(&TWO_DOWN, (100, 100));
        assert!(p.report(&[], (150, 200)).iter().all(|e| !matches!(e, Pointer::Motion { .. })));
    }

    #[test]
    fn eviocgabs_and_eviocgprop() {
        assert_eq!(crate::ior(0x40, 24), 0x80184540);
        assert_eq!(crate::ior(0x09, 96), 0x80604509);
        assert_eq!(crate::ior(0x18, 96), 0x80604518);
    }
}
