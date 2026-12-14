//! What JACK's thread uses allocates nothing: counted on this thread.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use core_midi::{Batch, Short, Tempo, Timebase, msg};

struct Counting;

thread_local!(static COUNT: Cell<u64> = const { Cell::new(0) });

// SAFETY: everything goes to the system's allocator; only a count is kept beside it.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        COUNT.set(COUNT.get() + 1);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        COUNT.set(COUNT.get() + 1);
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static A: Counting = Counting;

#[test]
fn a_period_allocates_nothing() {
    let mut b = Batch::with_capacity(256, 1024);
    let t = Timebase::new(48_000, 960, Tempo::DEFAULT).unwrap();
    let before = COUNT.get();
    let mut seen = 0;
    for period in 0..100u64 {
        b.clear();
        // More than fits, out of order, so refusing and sorting are counted too.
        for i in (0..300u32).rev() {
            let s = Short::from_bytes(&msg::note_on(0, i as u8, 100)).unwrap().on_channel(2);
            b.push(i as usize % 3, i % 64, s.as_bytes());
        }
        b.sort();
        seen += b.iter().count() as u64 + t.tick_at(period * 64) + t.frame_of(period);
    }
    let allocated = COUNT.get() - before;
    assert!(seen > 0);
    assert_eq!(allocated, 0);
}
