//! Time the link stamp's object pass in isolation. Give the objects in link order.
//! Run from the checkout after a release build, using the same Rust toolchain.
//! With d pointing at that build's release/deps directory:
//! rustc --edition 2021 -O -L dependency=$d --extern foldhash=$d/libfoldhash-<id>.rlib \
//!     --extern crc32fast=$d/libcrc32fast-<id>.rlib bench/build/object_hash.rs
//! ./object_hash app.o app.std/*.o app.entry.o
//! For instruction counts, pass METHOD=before or METHOD=after to run one method
//! 100 times and divide the process count by 100. Both read every object.
//! The third column is a separate estimate for avoiding one disk read while keeping
//! the original hasher. Production always reads the object.
use std::collections::hash_map::DefaultHasher;
use std::hash::{BuildHasher, Hash, Hasher};
use std::hint::black_box;
use std::time::Instant;

fn run(which: usize, paths: &[String], saved: &[Vec<u8>], big: usize) -> u64 {
    let mut stamp = DefaultHasher::new();
    for (i, path) in paths.iter().enumerate() {
        let data;
        let object = if which == 2 && i == big {
            &saved[i]
        } else {
            data = std::fs::read(path).unwrap();
            &data
        };
        match which {
            1 => {
                let fold = foldhash::fast::FixedState::with_seed(0x05ee_da57).hash_one(object);
                Some((object.len(), crc32fast::hash(object), fold)).hash(&mut stamp);
            }
            _ => Some(object).hash(&mut stamp),
        }
    }
    stamp.finish()
}

fn main() {
    let paths: Vec<_> = std::env::args().skip(1).collect();
    if let Ok(method) = std::env::var("METHOD") {
        let which = match method.as_str() {
            "before" => 0,
            "after" => 1,
            _ => panic!("expected before or after"),
        };
        for _ in 0..100 {
            black_box(run(which, &paths, &[], usize::MAX));
        }
        return;
    }
    let saved: Vec<_> = paths.iter().map(|p| std::fs::read(p).unwrap()).collect();
    let big = (0..paths.len()).max_by_key(|i| saved[*i].len()).unwrap();
    let mut rows = vec![vec![]; 4];
    for i in 0..103 {
        for j in 0..4 {
            let k = (i + j) % 4;
            let at = Instant::now();
            black_box(run(k, &paths, &saved, big));
            if i >= 2 {
                rows[k].push(at.elapsed());
            }
        }
    }
    print!(
        "{} objects {} bytes",
        paths.len(),
        saved.iter().map(Vec::len).sum::<usize>()
    );
    for (name, row) in ["before", "fold+crc", "big in memory", "control"]
        .iter()
        .zip(&mut rows)
    {
        row.sort();
        print!(
            " {name} {:.3}/{:.3}",
            row[0].as_secs_f64() * 1000.,
            row[50].as_secs_f64() * 1000.
        );
    }
    println!();
}
