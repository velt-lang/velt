//! TRIAL, thrown away afterwards: the waves of a finished pass lowered again on real threads, each with a context
//! of its own, and joined roughly.
use std::cell::RefCell;
use std::hash::{BuildHasher, Hash, Hasher};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Barrier, Mutex};
use std::time::Instant;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir;

use crate::lower::passes::{lower_passes, Want};
use crate::lower::{Cx, Work};
use crate::vir::{
    AggLayout, Callee, Const, FuncId, Function, Operand, Place, Rvalue, StaticData, Stmt,
    Terminator, Ty,
};
use crate::LowerOptions;

pub(in crate::lower) struct Shared<T>(pub T);
// SAFETY: a trial: what is in it is only read by the threads, or behind a lock.
unsafe impl<T> Send for Shared<T> {}
unsafe impl<T> Sync for Shared<T> {}

thread_local! {
    pub(in crate::lower) static DRAIN: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
    pub(in crate::lower) static OTHER: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
    static MINE: RefCell<Option<(Arc<Shared<Trial>>, usize)>> = const { RefCell::new(None) };
    static ORDER: RefCell<Vec<Vec<u32>>> = const { RefCell::new(vec![]) };
    static BACK: RefCell<FxHashSet<u32>> = RefCell::default();
    static BASE: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
}

static QUIET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static TURN: AtomicUsize = AtomicUsize::new(0);
#[inline(always)]
pub(in crate::lower) fn quiet() -> bool {
    QUIET.load(std::sync::atomic::Ordering::Relaxed)
}
pub(in crate::lower) fn turn(i: usize) {
    while TURN.load(SeqCst) != i {
        std::thread::yield_now();
    }
}
pub(in crate::lower) fn from_env() {
    if std::env::var_os("VELT_QUIET").is_some() {
        QUIET.store(true, SeqCst);
    }
}

type New = (Vec<(u64, StaticData)>, Vec<(u64, AggLayout)>);

pub(in crate::lower) struct Trial {
    k: usize,
    works: Vec<Work>,
    map: Arc<Shared<FxHashMap<Work, FuncId>>>,
    built: Vec<bool>,
    pub types: hir::TyTable,
    asks_mode: FxHashSet<FuncId>,
    fn_sites: FxHashMap<FuncId, velt_common::Span>,
    waves: Vec<Vec<u32>>,
    back: FxHashSet<u32>,
    barrier: Barrier,
    next: AtomicUsize,
    given: Mutex<Vec<New>>,
    busy: Mutex<Vec<f64>>,
}

pub(in crate::lower) fn wanted() -> Option<usize> {
    std::env::var("VELT_TRIAL")
        .ok()
        .and_then(|v| v.parse().ok())
}
pub(in crate::lower) fn mine() -> Option<(Arc<Shared<Trial>>, usize)> {
    MINE.with_borrow(|m| m.clone())
}
pub(in crate::lower) fn begin() {
    ORDER.with_borrow_mut(Vec::clear);
    BACK.with_borrow_mut(FxHashSet::clear);
    BASE.set(usize::MAX);
}
pub(in crate::lower) fn popped(f: FuncId, no: usize) {
    if BASE.get() == usize::MAX {
        BASE.set(no);
    }
    let no = no.wrapping_sub(BASE.get());
    ORDER.with_borrow_mut(|o| {
        if o.len() <= no {
            o.resize_with(no + 1, Vec::new);
        }
        o[no].push(f.0);
    });
}
pub(in crate::lower) fn back(f: FuncId) {
    BACK.with_borrow_mut(|b| _ = b.insert(f.0));
}

pub(in crate::lower) fn takes(w: &Work) -> bool {
    matches!(w, Work::Fn(..) | Work::Glue(..) | Work::Thunk(..))
}

impl Trial {
    pub(in crate::lower) fn of(cx: &Cx, k: usize) -> Trial {
        let mut works: Vec<(FuncId, Work)> =
            cx.work_map.iter().map(|(w, f)| (*f, w.clone())).collect();
        works.sort_by_key(|w| w.0 .0);
        Trial {
            k,
            built: cx.funcs.iter().map(Option::is_some).collect(),
            map: Arc::new(Shared(works.iter().map(|(f, w)| (w.clone(), *f)).collect())),
            works: works.into_iter().map(|w| w.1).collect(),
            types: cx.types.clone(),
            asks_mode: cx.asks_mode.clone(),
            fn_sites: cx.fn_sites.clone(),
            waves: ORDER.take(),
            back: BACK.take(),
            barrier: Barrier::new(k),
            next: AtomicUsize::new(0),
            given: Mutex::default(),
            busy: Mutex::new(vec![0.0; k]),
        }
    }
}

pub(in crate::lower) fn run(hir: &hir::Program, opts: &LowerOptions, t: Trial) -> ! {
    std::env::remove_var("VELT_TRIAL");
    std::env::remove_var("VELT_LOWER_PROFILE");
    QUIET.store(true, SeqCst);
    let (k, t) = (t.k, Arc::new(Shared(t)));
    eprintln!(
        "TRIAL {k} threads: {} waves, {} MB before",
        t.0.waves.len(),
        rss()
    );
    let given = Shared((hir, opts));
    let given = &given;
    std::thread::scope(|s| {
        for i in 0..k {
            let t = t.clone();
            std::thread::Builder::new()
                .stack_size(256 << 20)
                .spawn_scoped(s, move || {
                    let Shared((hir, opts)) = given;
                    MINE.set(Some((t, i)));
                    _ = lower_passes(hir, opts, Want::Program, false);
                    unreachable!()
                })
                .expect("a thread");
        }
    });
    unreachable!()
}

fn hash_static(s: &StaticData) -> u64 {
    let mut h = rustc_hash::FxBuildHasher.build_hasher();
    s.bytes.hash(&mut h);
    format!("{:?}", s.relocs).hash(&mut h);
    h.finish()
}

/// What putting the program's numbers into `f` goes over: every constant, every type of a local and of a place.
fn renumber(f: &mut Function, to: &[u32]) {
    let n = |x: &mut u32| *x = to.get(*x as usize).copied().unwrap_or(*x);
    let ty = |t: &mut Ty| {
        if let Ty::Agg(a) = t {
            n(&mut a.0);
        }
    };
    let constant = |c: &mut Const| match c {
        Const::Func(x) => n(&mut x.0),
        Const::Static(x) => n(&mut x.0),
        Const::Extern(x) => n(&mut x.0),
        _ => {}
    };
    let place = |p: &mut Place| {
        for x in p.proj.iter_mut() {
            if let crate::vir::Proj::Deref(t) = x {
                ty(t);
            }
        }
    };
    let op = |o: &mut Operand| match o {
        Operand::Const(c, t) => {
            constant(c);
            ty(t);
        }
        Operand::Copy(p) => place(p),
    };
    f.locals.iter_mut().for_each(|l| ty(&mut l.ty));
    for b in &mut f.blocks {
        for s in &mut b.stmts {
            match s {
                Stmt::Assign(p, rv) => {
                    place(p);
                    match rv {
                        Rvalue::Use(a) | Rvalue::Unary(_, a) | Rvalue::Cast(a, _) => op(a),
                        Rvalue::Binary(_, a, c) => {
                            op(a);
                            op(c);
                        }
                        Rvalue::Aggregate(_, ops) | Rvalue::Intrinsic(_, ops) => {
                            ops.iter_mut().for_each(op)
                        }
                        Rvalue::AddrOf(p) => place(p),
                    }
                }
                Stmt::MemCopy { dst, src, .. } => {
                    op(dst);
                    op(src);
                }
                Stmt::MemCopyDyn { dst, src, len, .. } => {
                    op(dst);
                    op(src);
                    op(len);
                }
                Stmt::MemSet { dst, byte, len } => {
                    op(dst);
                    op(byte);
                    op(len);
                }
                Stmt::Nop => {}
            }
        }
        match &mut b.term {
            Terminator::Call { callee, args, .. } => {
                match callee {
                    Callee::Func(f) => n(&mut f.0),
                    Callee::Ptr(through) => op(&mut through.target),
                    Callee::Extern(e) => n(&mut e.0),
                }
                args.iter_mut().for_each(op);
            }
            Terminator::Branch { cond: a, .. }
            | Terminator::Switch { value: a, .. }
            | Terminator::Return(a) => op(a),
            Terminator::Goto(_) | Terminator::Unreachable => {}
        }
    }
}

/// Thread `i`'s part, in the place of the pass's own functions.
pub(in crate::lower) fn work(cx: &mut Cx, t: &Trial, i: usize) -> ! {
    let r0 = rss();
    assert!(cx.funcs.is_empty() && cx.work_map.len() == 0);
    cx.funcs.resize_with(t.works.len(), || None);
    cx.work_map.base = Some(t.map.clone());
    if i == 0 {
        eprintln!(
            "TRIAL   a function's place in the list: {} bytes",
            std::mem::size_of::<Option<Function>>()
        );
    }
    cx.asks_mode.clone_from(&t.asks_mode);
    cx.fn_sites.clone_from(&t.fn_sites);
    let same: Vec<u32> = (0..200_000).collect();
    eprintln!(
        "TRIAL   thread {i} is set up: {r0} MB before the list of works, {} after",
        rss()
    );
    TURN.store(i + 1, SeqCst);
    t.barrier.wait();
    let ready = rss();
    let (mut beside, mut join, mut backs, mut numbers, mut functions) =
        (0.0, 0.0, 0.0, 0.0, 0usize);
    let mut statics: FxHashMap<u64, u32> = FxHashMap::default();
    let mut layouts: FxHashMap<u64, u32> = FxHashMap::default();
    let (mut all_statics, mut all_layouts): (Vec<StaticData>, Vec<AggLayout>) = (vec![], vec![]);
    let mut found: FxHashMap<Work, u32> = FxHashMap::default();
    let mut busy = 0.0;
    let whole = Instant::now();
    for (n, wave) in t.waves.iter().enumerate() {
        if i == 0 {
            t.next.store(0, SeqCst);
        }
        t.barrier.wait();
        let start = Instant::now();
        let (from_s, from_a) = (cx.statics.len(), cx.aggs.len());
        let mut own = vec![];
        if i == 0 || wave.len() >= 32 {
            loop {
                let at = t.next.fetch_add(8, SeqCst);
                if at >= wave.len() {
                    break;
                }
                for &f in &wave[at..(at + 8).min(wave.len())] {
                    if t.built[f as usize] && takes(&t.works[f as usize]) && !t.back.contains(&f) {
                        cx.build_now(FuncId(f), &t.works[f as usize]);
                        own.push(f);
                    }
                }
            }
        }
        let r = Instant::now();
        for f in &own {
            // One put away gets its numbers when it is taken out.
            if let Some(f) = cx.funcs[*f as usize].as_mut().filter(|f| !f.is_packed()) {
                renumber(f, &same);
            }
        }
        numbers += r.elapsed().as_secs_f64();
        let new: New = (
            cx.statics
                .iter()
                .skip(from_s)
                .map(|s| (hash_static(s), s.clone()))
                .collect(),
            cx.aggs
                .iter()
                .skip(from_a)
                .map(|a| {
                    (
                        rustc_hash::FxBuildHasher.hash_one(format!("{a:?}")),
                        a.clone(),
                    )
                })
                .collect(),
        );
        t.given.lock().unwrap().push(new);
        busy += start.elapsed().as_secs_f64();
        t.barrier.wait();
        if i == 0 {
            beside += start.elapsed().as_secs_f64();
            let j = Instant::now();
            for (s, a) in std::mem::take(&mut *t.given.lock().unwrap()) {
                for (h, s) in s {
                    let next = statics.len() as u32;
                    statics.entry(h).or_insert_with(|| {
                        all_statics.push(s);
                        next
                    });
                }
                for (h, a) in a {
                    let next = layouts.len() as u32;
                    layouts.entry(h).or_insert_with(|| {
                        all_layouts.push(a);
                        next
                    });
                }
            }
            for f in t.waves.get(n + 1).into_iter().flatten() {
                let next = found.len() as u32;
                found.insert(t.works[*f as usize].clone(), next);
            }
            join += j.elapsed().as_secs_f64();
            let b = Instant::now();
            for f in wave.iter().filter(|f| t.back.contains(f)) {
                if t.built[*f as usize] && takes(&t.works[*f as usize]) {
                    cx.build_now(FuncId(*f), &t.works[*f as usize]);
                    functions += 1;
                }
            }
            backs += b.elapsed().as_secs_f64();
        }
        t.barrier.wait();
    }
    let whole = whole.elapsed().as_secs_f64();
    t.busy.lock().unwrap()[i] = busy;
    t.barrier.wait();
    let made = cx.funcs.iter().filter(|f| f.is_some()).count();
    let away = cx.funcs.iter().flatten().filter(|f| f.is_packed()).count();
    eprintln!("TRIAL   thread {i}: {away} of them put away");
    eprintln!("TRIAL   thread {i}: {made} functions with those built within, busy {:.0} ms, of it numbers {:.0}", busy * 1e3, numbers * 1e3);
    t.barrier.wait();
    if i == 0 {
        eprintln!(
            "TRIAL {} threads: {:.0} ms in all; beside each other {:.0}, join {:.0} ({} statics, {} layouts), given back {:.0} ({functions} functions); {} MB when ready, {} MB at the end, {} at most",
            t.k, whole * 1e3, beside * 1e3, join * 1e3, all_statics.len(), all_layouts.len(), backs * 1e3, ready, rss(), hwm()
        );
        std::process::exit(0);
    }
    loop {
        std::thread::park();
    }
}

pub(in crate::lower) fn hwm() -> usize {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let l = s.lines().find(|l| l.starts_with("VmHWM")).unwrap_or("");
    l.split_whitespace()
        .nth(1)
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(0)
        / 1024
}

pub(in crate::lower) fn rss() -> usize {
    let s = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    s.split(' ')
        .nth(1)
        .and_then(|p| p.parse::<usize>().ok())
        .unwrap_or(0)
        * 4
        / 1024
}

/// The functions' works: those of the pass that is shared by the threads, and the thread's own.
#[derive(Default)]
pub(in crate::lower) struct WorkMap {
    base: Option<Arc<Shared<FxHashMap<Work, FuncId>>>>,
    own: FxHashMap<Work, FuncId>,
}

impl WorkMap {
    pub fn get(&self, w: &Work) -> Option<&FuncId> {
        let base = self.base.as_ref().and_then(|b| b.0.get(w));
        base.or_else(|| self.own.get(w))
    }
    pub fn contains_key(&self, w: &Work) -> bool {
        self.get(w).is_some()
    }
    pub fn insert(&mut self, w: Work, f: FuncId) -> Option<FuncId> {
        self.own.insert(w, f)
    }
    pub fn len(&self) -> usize {
        self.own.len() + self.base.as_ref().map_or(0, |b| b.0.len())
    }
    pub fn iter(&self) -> impl Iterator<Item = (&Work, &FuncId)> {
        self.base
            .iter()
            .flat_map(|b| b.0.iter())
            .chain(self.own.iter())
    }
    pub fn keys(&self) -> impl Iterator<Item = &Work> {
        self.iter().map(|x| x.0)
    }
}
