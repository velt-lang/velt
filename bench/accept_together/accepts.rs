//! Several threads accept on one non-blocking listener while clients connect one by one: does a call of
//! `accept` ever wait, though the socket is non-blocking? `rustc -O accepts.rs && ./accepts`.
//!
//! Each connection wakes every thread, so they race for it: one takes it, the others must be told at once
//! that there is none. A call that lasts longer than a second is reported with what ended it. `one`: the
//! threads share one socket; `copies`: each has a duplicate of it (`try_clone`).

use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};

const THREADS: usize = 4;

/// Ends the connection with a reset, which leaves no port waiting: Windows has 16,384 for clients, and keeps
/// one that closed first for two minutes.
#[cfg(windows)]
fn reset(c: TcpStream) {
    use std::os::windows::io::AsRawSocket;
    #[link(name = "ws2_32")]
    extern "system" {
        fn setsockopt(s: usize, level: i32, name: i32, value: *const u16, len: i32) -> i32;
    }
    // `SO_LINGER` (0x80) of `SOL_SOCKET` (0xffff): on, for no time.
    let linger = [1u16, 0];
    // SAFETY: an open socket and a `struct linger`.
    unsafe { setsockopt(c.as_raw_socket() as usize, 0xffff, 0x80, linger.as_ptr(), 4) };
}

#[cfg(not(windows))]
fn reset(c: TcpStream) {
    drop(c);
}

fn run(copies: bool, rounds: u64) -> u64 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let listener = Arc::new(listener);
    let start = Instant::now();
    let now = move || start.elapsed().as_micros() as u64 + 1;
    // When each thread's call began, in microseconds (0: none).
    let calls: Arc<Vec<AtomicU64>> = Arc::new((0..THREADS).map(|_| AtomicU64::new(0)).collect());
    let (taken, none) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    let longest = Arc::new(AtomicU64::new(0));
    let over = Arc::new(AtomicBool::new(false));
    let ready = Arc::new(AtomicUsize::new(0));
    let threads: Vec<_> = (0..THREADS)
        .map(|i| {
            let own = copies.then(|| {
                let l = listener.try_clone().unwrap();
                l.set_nonblocking(true).unwrap();
                l
            });
            let (listener, calls, taken, none, longest, over, ready) = (
                listener.clone(),
                calls.clone(),
                taken.clone(),
                none.clone(),
                longest.clone(),
                over.clone(),
                ready.clone(),
            );
            std::thread::spawn(move || {
                let l = own.as_ref().unwrap_or(&listener);
                ready.fetch_add(1, SeqCst);
                while !over.load(SeqCst) {
                    let t = now();
                    calls[i].store(t, SeqCst);
                    let r = l.accept();
                    calls[i].store(0, SeqCst);
                    longest.fetch_max(now() - t, SeqCst);
                    match r {
                        Ok(_) => taken.fetch_add(1, SeqCst),
                        Err(e) if e.kind() == ErrorKind::WouldBlock => none.fetch_add(1, SeqCst),
                        Err(e) => {
                            println!("  thread {i}: {e}");
                            0
                        }
                    };
                }
            })
        })
        .collect();
    while ready.load(SeqCst) < THREADS {
        std::thread::yield_now();
    }
    let mut waits = 0;
    for n in 1..=rounds {
        let c = loop {
            match TcpStream::connect(addr) {
                Ok(c) => break c,
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        let asked = Instant::now();
        while taken.load(SeqCst) < n && asked.elapsed() < Duration::from_secs(5) {
            std::thread::yield_now();
        }
        reset(c);
        if n % 64 == 0 {
            // Nobody connects for a moment: is a thread still in a call?
            let quiet = now();
            std::thread::sleep(Duration::from_millis(2));
            let inside = |a: &AtomicU64| matches!(a.load(SeqCst), t if t != 0 && t < quiet);
            if calls.iter().any(inside) {
                std::thread::sleep(Duration::from_secs(1));
                let held: Vec<_> = (0..THREADS).filter(|&i| inside(&calls[i])).collect();
                if !held.is_empty() {
                    waits += 1;
                    println!("  after {n} connections thread(s) {held:?} wait in accept for over a second");
                    if waits == 5 {
                        break;
                    }
                }
            }
        }
    }
    over.store(true, SeqCst);
    // A thread that waits goes on with a connection.
    for _ in 0..50 {
        if threads.iter().all(|t| t.is_finished()) {
            break;
        }
        let _ = TcpStream::connect(addr).map(reset);
        std::thread::sleep(Duration::from_millis(20));
    }
    println!(
        "{}: {} taken, {} times none, the longest call {} us, {waits} waits",
        if copies { "copies" } else { "one" },
        taken.load(SeqCst),
        none.load(SeqCst),
        longest.load(SeqCst)
    );
    waits
}

fn main() {
    let rounds = std::env::args()
        .nth(1)
        .map_or(30_000, |a| a.parse().unwrap());
    let waits = run(false, rounds) + run(true, rounds);
    println!(
        "VERDICT {}",
        if waits == 0 {
            "accept never waits"
        } else {
            "ACCEPT WAITS"
        }
    );
}
