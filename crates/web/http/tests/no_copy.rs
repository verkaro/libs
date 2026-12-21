//! That a body is sent from where it is: nothing near its size is asked of the allocator while it
//! goes. Alone in this file, since it counts for the whole process.

use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use web_http::{Pace, respond_within};

struct Counting;

/// The most asked for at once.
static MOST: AtomicUsize = AtomicUsize::new(0);

// SAFETY: the system's allocator, as it is.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        MOST.fetch_max(l.size(), Ordering::Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        MOST.fetch_max(n, Ordering::Relaxed);
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

#[test]
fn a_body_is_sent_from_where_it_is() {
    let body = vec![7; 2 << 20];
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = l.local_addr().unwrap();
    let reader = std::thread::spawn(move || {
        let (mut s, mut buf, mut got) = (TcpStream::connect(at).unwrap(), [0; 4096], 0);
        loop {
            match s.read(&mut buf).unwrap() {
                0 => return got,
                n => got += n,
            }
        }
    });
    let mut w = l.accept().unwrap().0;
    MOST.store(0, Ordering::Relaxed);
    let pace = Pace { bytes: 128 << 10, time: Duration::from_secs(20) };
    respond_within(&mut w, false, 200, &[], &body, pace).unwrap();
    let most = MOST.load(Ordering::Relaxed);
    drop(w);
    assert!(reader.join().unwrap() > body.len(), "the head and all of the body");
    assert!(most < 40_000, "{most} bytes were asked for at once");
}
