//! The memory work of an event, with the system's allocator and with the arena.
//! `arena <heap|arena> <tap|page> <events>`

use drip_vm::Arena;
use std::alloc::{Allocator, GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

struct Counted;
static CALLS: AtomicU64 = AtomicU64::new(0);

// SAFETY: passes everything on to the system's allocator.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        // SAFETY: the caller keeps the rules of `alloc`.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        CALLS.fetch_add(1, Relaxed);
        // SAFETY: the caller keeps the rules of `dealloc`.
        unsafe { System.dealloc(block, layout) }
    }
    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        CALLS.fetch_add(1, Relaxed);
        // SAFETY: the caller keeps the rules of `realloc`.
        unsafe { System.realloc(block, layout, size) }
    }
}

#[global_allocator]
static GLOBAL: Counted = Counted;

/// A tap that draws 100 rows: three short texts for each, and a list of what changed.
fn tap<A: Allocator + Copy>(memory: A) {
    let mut texts = Vec::new_in(memory);
    let mut changes = Vec::new_in(memory);
    for row in 0..100u64 {
        for part in ["Attended ", " of 40 classes", "%"] {
            let mut text = Vec::new_in(memory);
            text.extend_from_slice(part.as_bytes());
            text.extend_from_slice(&[b'0' + (row % 10) as u8; 3]);
            texts.push(text);
            changes.push([row; 4]);
        }
    }
    black_box((&texts, &changes));
}

/// Reading a web page of 600 KB: the page itself, its 20,000 words, and a list of their places.
fn page<A: Allocator + Copy>(memory: A) {
    let mut body = Vec::new_in(memory);
    for _ in 0..150 {
        body.extend_from_slice(&[b'x'; 4096]);
    }
    let mut words = Vec::new_in(memory);
    let mut places = Vec::new_in(memory);
    for word in body.chunks(30) {
        let mut text = Vec::with_capacity_in(word.len(), memory);
        text.extend_from_slice(word);
        words.push(text);
        places.push(words.len());
    }
    black_box((&words, &places));
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut next = || args.next().expect("arena <heap|arena> <tap|page> <events>");
    let (how, what, events) = (next(), next(), next().parse::<u32>().unwrap());
    let mut arena = Arena::new(64 << 20);
    let mut run = || match (how.as_str(), what.as_str()) {
        ("heap", "tap") => tap(std::alloc::Global),
        ("heap", "page") => page(std::alloc::Global),
        ("arena", what) => {
            if what == "tap" {
                tap(&arena)
            } else {
                page(&arena)
            }
            arena.reset();
        }
        _ => panic!("arena <heap|arena> <tap|page> <events>"),
    };
    for _ in 0..5 {
        run();
    }
    let calls = CALLS.load(Relaxed);
    let start = Instant::now();
    for _ in 0..events {
        run();
    }
    let time = start.elapsed() / events.max(1);
    let calls = (CALLS.load(Relaxed) - calls) / u64::from(events.max(1));
    println!("{how:5} {what:4}: {time:>9.1?} an event, {calls:>6} allocator calls");
}
