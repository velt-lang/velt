//! The checking mode of the optimized-VIR cache (`store`): entries round-trip, a second build
//! hits every group it stored, an edit misses its group and its callers only, and a hit whose
//! bytes differ from the build's own optimization stops the build.

use std::collections::HashMap;
use std::sync::Mutex;

use super::store::{check, entry, entry_key, read_entry, write_entry, Checked, Lowered};
use crate::testkit::builder::*;
use crate::{OptCache, OptLevel, PassTimings, Served};
use velt_vir::vir::*;

/// The inliner's share for library functions the tests store entries under.
const SHARE: (u64, u64) = (1, 1);

/// A cache in memory.
#[derive(Default)]
struct Memory(Mutex<HashMap<Vec<u8>, Vec<u8>>>);

impl OptCache for Memory {
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.0.lock().unwrap().get(key).cloned()
    }

    fn put(&self, key: &[u8], value: &[u8]) {
        self.0.lock().unwrap().insert(key.to_vec(), value.to_vec());
    }
}

/// Exported (kept whatever inlines them): `leaf` multiplying by `k`, `caller` calling it and
/// adding one, `other` on its own, and `user` calling both.
fn program(k: i128) -> Program {
    let mut pb = ProgramBuilder::new();
    let leaf = pb.add({
        let mut fb = FuncBuilder::export("_V3stdP1aN4leaf", &[Ty::I64], Ty::I64);
        let b = fb.block();
        let x = fb.param(0);
        let y = fb.local(Ty::I64);
        fb.assign(b, y, bin(BinOp::Mul, copy_local(x), int(k, Ty::I64)));
        fb.ret(b, copy_local(y));
        fb.finish()
    });
    let caller = pb.add({
        let mut fb = FuncBuilder::export("_V3stdP1aN6caller", &[Ty::I64], Ty::I64);
        let x = fb.param(0);
        let (y, z) = (fb.local(Ty::I64), fb.local(Ty::I64));
        let b = fb.block();
        let next = fb.call(b, Callee::Func(leaf), vec![copy_local(x)], Some(y));
        fb.assign(next, z, bin(BinOp::Add, copy_local(y), int(1, Ty::I64)));
        fb.ret(next, copy_local(z));
        fb.finish()
    });
    let other = pb.add({
        let mut fb = FuncBuilder::export("_V3stdP1aN5other", &[Ty::I64], Ty::I64);
        let x = fb.param(0);
        let y = fb.local(Ty::I64);
        let b = fb.block();
        fb.assign(b, y, bin(BinOp::Sub, copy_local(x), int(7, Ty::I64)));
        fb.ret(b, copy_local(y));
        fb.finish()
    });
    pb.add({
        let mut fb = FuncBuilder::export("user", &[Ty::I64], Ty::I64);
        let x = fb.param(0);
        let (a, c) = (fb.local(Ty::I64), fb.local(Ty::I64));
        let b = fb.block();
        let next = fb.call(b, Callee::Func(caller), vec![copy_local(x)], Some(a));
        let last = fb.call(next, Callee::Func(other), vec![copy_local(a)], Some(c));
        fb.ret(last, copy_local(c));
        fb.finish()
    });
    pb.finish()
}

/// `program` optimized for release, checked against `cache`.
fn build(mut program: Program, cache: &Memory) -> Checked {
    let lowered = Lowered::of(&program, Served::default());
    crate::optimize_timed(&mut program, OptLevel::Speed, &mut PassTimings::new());
    check(&program, &lowered, SHARE, cache)
}

#[test]
fn an_entry_round_trips_and_cut_bytes_are_a_miss() {
    let e = vec![
        ("a".to_string(), vec![1, 2, 3]),
        ("b$present".to_string(), vec![]),
    ];
    let bytes = write_entry(&e);
    assert_eq!(read_entry(&bytes), Some(e));
    assert_eq!(read_entry(&bytes[..bytes.len() - 1]), None);
    let mut longer = bytes.clone();
    longer.push(0);
    assert_eq!(read_entry(&longer), None);
    let mut other_version = bytes;
    other_version[0] ^= 1;
    assert_eq!(read_entry(&other_version), None);
}

#[test]
fn a_second_build_hits_every_group_the_first_stored() {
    let cache = Memory::default();
    let first = build(program(3), &cache);
    assert!(first.stored >= 3, "{first:?}");
    assert_eq!(first.hits, 0);
    let second = build(program(3), &cache);
    assert_eq!(second.hits, first.stored, "{second:?}");
    assert_eq!(second.stored, 0);
}

#[test]
fn an_edit_misses_its_group_and_its_callers_only() {
    let cache = Memory::default();
    let first = build(program(3), &cache);
    let edited = build(program(5), &cache);
    // `leaf` and `caller` (and `user`, which calls `caller`) miss; `other` hits.
    assert_eq!(edited.hits, 1, "{edited:?}");
    assert_eq!(edited.hits + edited.stored, first.stored);
}

#[test]
#[should_panic(expected = "optimized-VIR cache's entry for the group of `_V3stdP1aN5other`")]
fn a_hit_that_differs_from_the_build_stops_it() {
    let cache = Memory::default();
    build(program(3), &cache);
    // An entry another optimization wrote under `other`'s key, as a key that missed an input
    // would let through: `other`'s body from a program where it subtracts another constant.
    let mut changed = program(3);
    let lowered = Lowered::of(&changed, Served::default());
    let other = (changed.funcs.iter_mut())
        .find(|f| f.symbol == "_V3stdP1aN5other")
        .unwrap();
    other.blocks[0].term = Terminator::Return(int(8, Ty::I64));
    crate::optimize_timed(&mut changed, OptLevel::Speed, &mut PassTimings::new());
    let names = super::Names::of(&changed);
    let index = (changed.funcs.iter().enumerate())
        .map(|(i, f)| (f.symbol.as_str(), i))
        .collect();
    let symbols = changed.funcs.iter().map(|f| f.symbol.clone()).collect();
    let wrong = entry(
        &changed,
        &names,
        &index,
        &symbols,
        &["_V3stdP1aN5other".to_string()],
    )
    .unwrap();
    let key = lowered.key_of("_V3stdP1aN5other").unwrap();
    cache.put(&entry_key(key, SHARE), &write_entry(&wrong));
    build(program(3), &cache);
}
