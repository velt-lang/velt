//! What each module-level value's initializer read, noted while it runs: which of them a changed
//! value or function is in (refresh.rs). Only a [`super::DevSession`]'s code has this; every other
//! build is compiled without it.
//!
//! While an initializer (`velt_vir::SLOT_INIT`) runs, the word [`Notes::now`] says which slot's and
//! for which time (its token); else it is 0. Every function of the program asks for it when it
//! starts, and notes itself for that slot, as does the function that gives the block to reach a
//! slot, with the slot it is asked for. The notes are a list of (token, what), each once: a table
//! of their hashes says which there are. The program only adds to it, and the session only reads
//! it ([`Notes::made_of`]), once per reload: it grows with what the initializers run, not with
//! the program.
//!
//! Noted too:
//! - that the initializer came to its end: without it nothing is known of the value;
//! - that it started something that goes on after it (a promise: [`goes_on`]), whose later reads
//!   nothing notes. Only its own thread counts, told by the stack.
//!
//! What another thread reads meanwhile is noted as well (an initializer that waits for a task
//! reads what the task does): at worst a value is made again that needn't be.
//!
//! The function that adds a note is built here once per session, in Cranelift IR like the
//! trampolines.

use std::sync::atomic::{AtomicU64, Ordering};

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{self, types, AbiParam, AtomicRmwOp, InstBuilder, MemFlags};
use cranelift_codegen::isa::CallConv;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{Linkage, Module};
use rustc_hash::{FxHashMap, FxHashSet};
use velt_vir::vir::{Callee, Program};

use super::refresh::slot_of;
use crate::CodegenResult;

/// The table's words, a power of two, and how many of them may be used before nothing is noted
/// any more, and everything counts as read. The system gives only the pages that are written.
const WORDS: u64 = 1 << 21;
const FULL: u64 = WORDS / 4 * 3;

/// The words before the table, which the list is after: two words a note, of what and for which
/// token (0: not written yet).
const NOW: usize = 0;
const BASE: usize = 1;
const COUNT: usize = 2;
const HEAD: usize = 8;
const LIST: usize = HEAD + WORDS as usize;

/// What an initializer may have noted besides functions and slots.
const ENDED: u64 = 1;
const GOES_ON: u64 = 2;

/// How far below an initializer's frame its own thread's stack is taken to reach.
const OWN_STACK: i64 = 1 << 20;

/// The functions of std that make code below notes of its own: no program's function changes them.
const UNNOTED: &str = "_V3stdP4langP5hooksP";

/// The hooks that make a promise or a task, which may go on when their caller is done.
const GOING_ON: [&str; 8] = [
    velt_common::std_hook!(sched_box),
    velt_common::std_hook!(sched_spawn),
    velt_common::std_hook!(sched_spawn_fut),
    velt_common::std_hook!(sched_all),
    velt_common::std_hook!(sched_race),
    velt_common::std_hook!(sched_latch_wait),
    velt_common::std_hook!(sched_microtask),
    velt_common::std_hook!(sched_sleep),
];

/// A session's notes. Never freed: loaded code writes them until the process ends.
pub(crate) struct Notes {
    words: &'static [AtomicU64],
    /// The address of the function that adds one.
    add: usize,
    /// Each slot's token, which [`Self::now`] holds while its initializer runs: the slot, and how
    /// often it was made.
    tokens: FxHashMap<u32, &'static AtomicU64>,
    /// The symbols the hooks of [`GOING_ON`] have.
    going_on: Vec<String>,
}

/// What code is compiled with to make notes: addresses.
#[derive(Clone)]
pub(crate) struct NoteCode {
    pub now: i64,
    pub base: i64,
    pub add: i64,
    /// The word of each slot's token.
    tokens: FxHashMap<u32, i64>,
    /// The functions and externs of [`GOING_ON`], by index.
    going_on: (FxHashSet<u32>, FxHashSet<u32>),
}

/// What a function notes when it starts.
pub(crate) enum AtStart {
    Nothing,
    /// Itself, under this key.
    Itself(u64),
    /// The slot its first argument names.
    Slot,
    /// It is an initializer, whose token is at this address.
    Initializer(i64),
}

impl NoteCode {
    pub fn at_start(&self, symbol: &str) -> AtStart {
        if let Some(slot) = slot_of(symbol) {
            return (self.tokens.get(&slot)).map_or(AtStart::Nothing, |&t| AtStart::Initializer(t));
        }
        match symbol {
            "_Gmodule_state" | "_Gmodule_state_process" => AtStart::Slot,
            s if s.starts_with("_Gmodule_") || s.starts_with(UNNOTED) => AtStart::Nothing,
            s => AtStart::Itself(function(s)),
        }
    }

    /// Does a call of `callee` start something that goes on after its caller?
    pub fn goes_on(&self, callee: &Callee) -> bool {
        match callee {
            Callee::Func(f) => self.going_on.0.contains(&f.0),
            Callee::Extern(e) => self.going_on.1.contains(&e.0),
            Callee::Ptr { .. } => false,
        }
    }
}

/// The key of a function: that of the one whose body it is a part of (`load$poll`: `load`).
fn function(symbol: &str) -> u64 {
    let name = symbol.split_once('$').map_or(symbol, |(name, _)| name);
    velt_vir::tls::stable_id(name) | FUNCTION
}

/// The key of slot `slot`.
fn slot(slot: u32) -> u64 {
    u64::from(slot) + SLOTS
}

const SLOTS: u64 = 16;

/// The bit only functions' keys have.
const FUNCTION: u64 = 1 << 63;

/// What the hash of a note is mixed with ([`build`]).
const MIX: [u64; 3] = [
    0x9e37_79b9_7f4a_7c15,
    0xbf58_476d_1ce4_e5b9,
    0x94d0_49bb_1331_11eb,
];

impl Notes {
    pub fn new() -> Result<Notes, String> {
        let words: Vec<u64> = vec![0; LIST + 2 * FULL as usize];
        let words: &'static mut [u64] = words.leak();
        // SAFETY: an `AtomicU64` is a `u64` in memory, and nothing else has this one.
        let words: &'static [AtomicU64] =
            unsafe { std::slice::from_raw_parts(words.as_ptr().cast(), words.len()) };
        let going_on = GOING_ON.iter().flat_map(|name| {
            let hook = (velt_common::std_hooks::HOOKS.iter()).find(|h| h.qualified() == *name);
            // A prebuilt module's entry, and the extern std's own code calls.
            let externs = hook.map(|h| {
                let entry = velt_common::std_hooks::prebuilt::symbol(h);
                [entry, format!("velt_{}", h.name)]
            });
            (externs.into_iter().flatten()).chain([velt_vir::mangle::mangle(name)])
        });
        Ok(Notes {
            words,
            add: build(words.as_ptr() as i64)?,
            tokens: FxHashMap::default(),
            going_on: going_on.collect(),
        })
    }

    /// What the version `program` is compiled with.
    pub fn code(&mut self, program: &Program) -> NoteCode {
        let slots = program.funcs.iter().filter_map(|f| slot_of(&f.symbol));
        let tokens = slots.map(|s| (s, std::ptr::from_ref(self.token(s)) as i64));
        let tokens = tokens.collect();
        let going = |s: &String| self.going_on.contains(s);
        let funcs = (0u32..).zip(&program.funcs);
        let externs = (0u32..).zip(&program.externs);
        let going_on = (
            funcs
                .filter(|(_, f)| going(&f.symbol))
                .map(|(i, _)| i)
                .collect(),
            externs
                .filter(|(_, e)| going(&e.symbol))
                .map(|(i, _)| i)
                .collect(),
        );
        let word = |i: usize| self.words[i..].as_ptr() as i64;
        NoteCode {
            now: word(NOW),
            base: word(BASE),
            add: self.add as i64,
            tokens,
            going_on,
        }
    }

    fn token(&mut self, slot: u32) -> &'static AtomicU64 {
        (self.tokens.entry(slot)).or_insert_with(|| super::leaked(u64::from(slot) + 1))
    }

    /// The initializer of `slot` runs again: what it noted before says nothing about its value.
    pub fn again(&mut self, slot: u32) {
        self.token(slot).fetch_add(1 << 32, Ordering::AcqRel);
    }

    /// Every initializer runs again, for a block of its own.
    pub fn all_again(&mut self) {
        for token in self.tokens.values() {
            token.fetch_add(1 << 32, Ordering::AcqRel);
        }
    }

    /// The notes there are, as (token, what).
    fn list(&self) -> impl Iterator<Item = (u64, u64)> + '_ {
        let n = self.words[COUNT].load(Ordering::Acquire).min(FULL) as usize;
        let list = self.words[LIST..][..2 * n].as_chunks::<2>().0;
        (list.iter()).map(|[what, token]| {
            let token = token.load(Ordering::Acquire);
            (token, what.load(Ordering::Relaxed))
        })
    }

    /// The slots of `all` whose values may be made of what the slots `from` hold or the functions
    /// `ran` (symbols) do, `from` with them, in their order: one that read none of these, nor a
    /// slot that did, is not among them.
    pub fn made_of(&self, all: &[u32], from: &[u32], ran: &[&str]) -> Vec<u32> {
        let full = self.words[COUNT].load(Ordering::Acquire) >= FULL;
        // A changed function that notes nothing: whoever ran it isn't known.
        if full || ran.iter().any(|s| s.starts_with(UNNOTED)) {
            return all.to_vec();
        }
        let ran: FxHashSet<u64> = ran.iter().map(|s| function(s)).collect();
        let token = |s: &u32| Some((self.tokens.get(s)?.load(Ordering::Acquire), *s));
        let slots: FxHashMap<u64, u32> = all.iter().filter_map(token).collect();
        // Those that ended, those to make again whatever they read, and who read each slot.
        let mut ended: FxHashSet<u32> = FxHashSet::default();
        let mut again: FxHashSet<u32> = from.iter().copied().collect();
        let mut readers: FxHashMap<u64, Vec<u32>> = FxHashMap::default();
        for (token, what) in self.list() {
            let Some(&s) = slots.get(&token) else {
                continue;
            };
            match what {
                ENDED => _ = ended.insert(s),
                GOES_ON => _ = again.insert(s),
                f if f & FUNCTION != 0 => {
                    if ran.contains(&f) {
                        again.insert(s);
                    }
                }
                read => readers.entry(read).or_default().push(s),
            }
        }
        again.extend(all.iter().filter(|s| !ended.contains(s)));
        let mut todo: Vec<u32> = again.iter().copied().collect();
        while let Some(s) = todo.pop() {
            for &reader in readers.get(&slot(s)).into_iter().flatten() {
                if again.insert(reader) {
                    todo.push(reader);
                }
            }
        }
        (all.iter().copied())
            .filter(|s| again.contains(s))
            .collect()
    }
}

/// Builds `add(token, what)`, which adds the note to the list among `words` ([`Notes`]) unless its
/// hash is in the table: its address.
fn build(words: i64) -> CodegenResult<usize> {
    let isa = crate::isa::make_isa(&crate::host_triple(), Some("native"), false, true)?;
    let mut module = JITModule::new(JITBuilder::with_isa(
        isa,
        cranelift_module::default_libcall_names(),
    ));
    let mut ctx = module.make_context();
    ctx.func.signature = signature(module.isa().default_call_conv());
    let id = module
        .declare_function("velt_dev_note", Linkage::Local, &ctx.func.signature)
        .map_err(|e| format!("codegen: declaring the notes' function: {e}"))?;
    let mut fctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fctx);
    let flags = MemFlags::trusted();
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    let [look, taken, free, next, done] = [(); 5].map(|()| b.create_block());
    let at = b.append_block_param(look, types::I64);

    // The hash, never 0, and its place.
    b.switch_to_block(entry);
    let (token, what) = (b.block_params(entry)[0], b.block_params(entry)[1]);
    let h = b.ins().imul_imm(token, MIX[0] as i64);
    let h = b.ins().bxor(h, what);
    let h = b.ins().imul_imm(h, MIX[1] as i64);
    let high = b.ins().ushr_imm(h, 29);
    let h = b.ins().bxor(h, high);
    let h = b.ins().imul_imm(h, MIX[2] as i64);
    let high = b.ins().ushr_imm(h, 32);
    let h = b.ins().bxor(h, high);
    let h = b.ins().bor_imm(h, 1);
    let first = b.ins().ushr_imm(h, 43);
    b.ins().jump(look, &[first.into()]);

    b.switch_to_block(look);
    let offset = b.ins().ishl_imm(at, 3);
    let place = b.ins().iadd_imm(offset, words + HEAD as i64 * 8);
    let there = b.ins().atomic_load(types::I64, flags, place);
    b.ins().brif(there, taken, &[], free, &[]);

    b.switch_to_block(taken);
    let same = b.ins().icmp(IntCC::Equal, there, h);
    b.ins().brif(same, done, &[], next, &[]);

    b.switch_to_block(next);
    let after = b.ins().iadd_imm(at, 1);
    let after = b.ins().band_imm(after, WORDS as i64 - 1);
    b.ins().jump(look, &[after.into()]);

    // Another thread may take the place first: then it is looked at again.
    b.switch_to_block(free);
    let count = b.ins().iconst(types::I64, words + COUNT as i64 * 8);
    let one = b.ins().iconst(types::I64, 1);
    let used = b
        .ins()
        .atomic_rmw(types::I64, flags, AtomicRmwOp::Add, count, one);
    let room = b.ins().icmp_imm(IntCC::UnsignedLessThan, used, FULL as i64);
    let put = b.create_block();
    b.ins().brif(room, put, &[], done, &[]);
    b.switch_to_block(put);
    let zero = b.ins().iconst(types::I64, 0);
    let was = b.ins().atomic_cas(flags, place, zero, h);
    let list = b.create_block();
    b.ins().brif(was, look, &[at.into()], list, &[]);
    b.switch_to_block(list);
    let offset = b.ins().ishl_imm(used, 4);
    let note = b.ins().iadd_imm(offset, words + LIST as i64 * 8);
    b.ins().store(flags, what, note, 0);
    let written = b.ins().iadd_imm(note, 8);
    b.ins().atomic_store(flags, token, written);
    b.ins().jump(done, &[]);

    b.switch_to_block(done);
    b.ins().return_(&[]);
    b.seal_all_blocks();
    b.finalize();
    module
        .define_function(id, &mut ctx)
        .map_err(|e| format!("codegen: the notes' function: {e:?}"))?;
    module
        .finalize_definitions()
        .map_err(|e| format!("codegen: the notes' function: {e}"))?;
    let address = module.get_finalized_function(id) as usize;
    // Its memory stays mapped, as every version's does.
    std::mem::forget(module);
    Ok(address)
}

/// `(token, what)`.
fn signature(call_conv: CallConv) -> ir::Signature {
    let mut sig = ir::Signature::new(call_conv);
    sig.params = vec![AbiParam::new(types::I64); 2];
    sig
}

/// What an initializer started with ([`NoteIn::end`]): its token, and the words [`NOW`] and
/// [`BASE`] as they were.
#[derive(Clone, Copy)]
pub(crate) struct Started {
    token: ir::Value,
    now: ir::Value,
    base: ir::Value,
}

/// The code that makes notes in one function. `call_conv` is the module's.
pub(crate) struct NoteIn<'a> {
    pub code: &'a NoteCode,
    pub call_conv: CallConv,
}

impl NoteIn<'_> {
    fn load(&self, b: &mut FunctionBuilder, address: i64) -> ir::Value {
        let p = b.ins().iconst(types::I64, address);
        b.ins().load(types::I64, MemFlags::trusted(), p, 0)
    }

    fn store(&self, b: &mut FunctionBuilder, address: i64, v: ir::Value) {
        let p = b.ins().iconst(types::I64, address);
        b.ins().store(MemFlags::trusted(), v, p, 0);
    }

    fn add(&self, b: &mut FunctionBuilder, token: ir::Value, what: ir::Value) {
        let sig = b.import_signature(signature(self.call_conv));
        let add = b.ins().iconst(types::I64, self.code.add);
        b.ins().call_indirect(sig, add, &[token, what]);
    }

    /// Notes what `what` makes while an initializer runs; the code goes on in a new block.
    fn note(
        &self,
        b: &mut FunctionBuilder,
        own: bool,
        what: impl Fn(&mut FunctionBuilder) -> ir::Value,
    ) {
        let (some, on) = (b.create_block(), b.create_block());
        b.set_cold_block(some);
        let token = self.load(b, self.code.now);
        b.ins().brif(token, some, &[], on, &[]);
        b.switch_to_block(some);
        if own {
            // Is it on the stack of the thread the initializer runs on?
            let mine = b.create_block();
            b.set_cold_block(mine);
            let base = self.load(b, self.code.base);
            let sp = b.ins().get_stack_pointer(types::I64);
            let below = b.ins().isub(base, sp);
            let near = b.ins().icmp_imm(IntCC::UnsignedLessThan, below, OWN_STACK);
            b.ins().brif(near, mine, &[], on, &[]);
            b.switch_to_block(mine);
        }
        let what = what(b);
        self.add(b, token, what);
        b.ins().jump(on, &[]);
        b.switch_to_block(on);
    }

    /// At the start of function `symbol`, whose parameters are `params`; `Some`: it is an
    /// initializer, which [`Self::end`] ends.
    pub fn start(
        &self,
        b: &mut FunctionBuilder,
        symbol: &str,
        params: &[ir::Value],
    ) -> Option<Started> {
        match (self.code.at_start(symbol), params.first()) {
            (AtStart::Itself(key), _) => {
                self.note(b, false, |b| b.ins().iconst(types::I64, key as i64));
            }
            (AtStart::Slot, Some(&slot)) => {
                self.note(b, false, |b| b.ins().iadd_imm(slot, SLOTS as i64));
            }
            (AtStart::Initializer(token), _) => {
                let started = Started {
                    token: self.load(b, token),
                    now: self.load(b, self.code.now),
                    base: self.load(b, self.code.base),
                };
                let sp = b.ins().get_stack_pointer(types::I64);
                self.store(b, self.code.base, sp);
                self.store(b, self.code.now, started.token);
                return Some(started);
            }
            _ => {}
        }
        None
    }

    /// Before an initializer returns.
    pub fn end(&self, b: &mut FunctionBuilder, started: Started) {
        let ended = b.ins().iconst(types::I64, ENDED as i64);
        self.add(b, started.token, ended);
        self.store(b, self.code.now, started.now);
        self.store(b, self.code.base, started.base);
    }

    /// Before a call that starts something that goes on after it ([`NoteCode::goes_on`]).
    pub fn goes_on(&self, b: &mut FunctionBuilder) {
        self.note(b, true, |b| b.ins().iconst(types::I64, GOES_ON as i64));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(notes: &Notes, slot: u32, what: u64) {
        let token = notes.tokens[&slot].load(Ordering::Relaxed);
        // SAFETY: `build` compiled it with the host's C convention and this signature.
        let add: extern "C" fn(u64, u64) = unsafe { std::mem::transmute(notes.add) };
        add(token, what);
    }

    fn notes(slots: u32) -> Notes {
        let mut notes = Notes::new().unwrap();
        (0..slots).for_each(|s| _ = notes.token(s));
        notes
    }

    #[test]
    fn a_value_is_made_again_when_it_read_one_that_is() {
        let mut notes = notes(6);
        let all = [0, 1, 2, 3, 4, 5];
        // 1 read 0, 2 read 1, 3 ran `f`, 4 neither, 5 did not end.
        add(&notes, 1, slot(0));
        add(&notes, 2, slot(1));
        add(&notes, 3, function("f$poll"));
        add(&notes, 4, function("g"));
        (0..5).for_each(|s| add(&notes, s, ENDED));
        assert_eq!(notes.made_of(&all, &[0], &[]), [0, 1, 2, 5]);
        assert_eq!(notes.made_of(&all, &[1], &[]), [1, 2, 5]);
        assert_eq!(notes.made_of(&all, &[], &["f"]), [3, 5]);
        assert_eq!(notes.made_of(&all, &[], &["h"]), [5]);
        // One that left something running read everything.
        add(&notes, 4, GOES_ON);
        assert_eq!(notes.made_of(&all, &[], &["h"]), [4, 5]);
        // Of a value made again, what it read before says nothing.
        notes.again(2);
        add(&notes, 2, ENDED);
        assert_eq!(notes.made_of(&all, &[0], &[]), [0, 1, 4, 5]);
        // A function that notes nothing changed: any may have run it.
        let hook = format!("{UNNOTED}5errorN1f");
        assert_eq!(notes.made_of(&all, &[], &[&hook]), all);
    }

    #[test]
    fn a_note_is_listed_once_whoever_adds_it() {
        let notes = notes(8);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| (0..8).for_each(|i| (0..2000).for_each(|n| add(&notes, i, slot(n)))));
            }
        });
        let mut list: Vec<(u64, u64)> = notes.list().filter(|n| n.0 != 0).collect();
        assert_eq!(list.len(), 16_000);
        list.sort_unstable();
        list.dedup();
        assert_eq!(list.len(), 16_000);
    }

    #[test]
    fn with_no_room_left_every_value_is_made_again() {
        let notes = notes(3);
        (0..3).for_each(|s| add(&notes, s, ENDED));
        assert_eq!(notes.made_of(&[0, 1, 2], &[1], &[]), [1]);
        notes.words[COUNT].store(FULL, Ordering::Relaxed);
        add(&notes, 0, slot(1));
        assert_eq!(notes.made_of(&[0, 1, 2], &[1], &[]), [0, 1, 2]);
    }

    /// What a reload pays in a program of 30,000 functions: 1,500 values, each of which ran 100 of
    /// them, asked for one changed function and for all of them.
    /// `cargo test --release -p velt_codegen_cl -- --ignored --nocapture made_of_at_size`
    #[test]
    #[ignore = "a measurement"]
    fn made_of_at_size() {
        let (slots, functions) = (1500u32, 30_000u32);
        let notes = notes(slots);
        let names: Vec<String> = (0..functions).map(|f| format!("_V4main6f{f:05}")).collect();
        for s in 0..slots {
            for i in 0..100 {
                add(
                    &notes,
                    s,
                    function(&names[(s * 37 + i * 211) as usize % names.len()]),
                );
            }
            add(&notes, s, ENDED);
        }
        let all: Vec<u32> = (0..slots).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        for ran in [&names[..1], &names[..]] {
            let start = std::time::Instant::now();
            let again = notes.made_of(&all, &[], ran).len();
            let (n, took) = (ran.len(), start.elapsed());
            println!("{n} changed functions: {again} values made again, {took:?}");
        }
    }
}
