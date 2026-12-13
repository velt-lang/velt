//! Fill a build cache with `count` packed entries of kind `cl` (compiled functions), to measure
//! what a grown cache costs a build: `cargo run --release -p velt_build_cache --example
//! fill_cache -- <root> <count> [collect]`. Keys and sizes (100 bytes to 4 KB) are pseudo-random
//! from a fixed seed; with `collect`, garbage collection runs at the end (as a build's does once
//! an hour), under the default size limit. `<root> <count> check` stores nothing: it reads the
//! first `count` keys back, as one new process would, and prints how many it found and the time
//! that took (the file uses only the crate's public API, so it builds against older versions too).

use std::path::Path;

use velt_build_cache::{Cache, Key, DEFAULT_LIMIT};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(root), Some(count)) = (
        args.first(),
        args.get(1).and_then(|c| c.parse::<u64>().ok()),
    ) else {
        eprintln!("usage: fill_cache <root> <count> [collect | check]");
        std::process::exit(2);
    };
    let cache = Cache::new(Path::new(root), DEFAULT_LIMIT);
    if args.get(2).map(String::as_str) == Some("check") {
        let start = std::time::Instant::now();
        let found = (0..count)
            .filter(|i| {
                let key = Key::of(&[b"fill", &i.to_le_bytes()]);
                cache.get_key("cl", &key).is_some()
            })
            .count();
        println!(
            "found {found} of {count} in {} us",
            start.elapsed().as_micros()
        );
        return;
    }
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut value = Vec::new();
    for i in 0..count {
        let key = Key::of(&[b"fill", &i.to_le_bytes()]);
        let len = 100 + (next() % 4000) as usize;
        value.clear();
        value.extend((0..len).map(|_| next() as u8));
        cache.put_key("cl", &key, &value);
    }
    if args.get(2).map(String::as_str) == Some("collect") {
        let (before, after) = cache.collect_garbage(DEFAULT_LIMIT);
        println!("collected: {before:?} -> {after:?}");
    }
    println!("{:?}", cache.usage());
}
