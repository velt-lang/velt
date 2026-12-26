//! Numbers of a context that lowered functions of the same program beside this one ([`Beside`]),
//! as this one's: how a function lowered there is taken over (take.rs).
//!
//! Both contexts start a pass with the same types, so a type of the pass's start has one number in
//! both; a later one is made here from its parts. A layout is known by the question it is the answer
//! to, a function by what it is built for, a static by what it is (statics.rs) or by its bytes.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use rustc_hash::FxHashMap;
use velt_sema::hir::TyId;

use super::take::{Ids, Why};
use super::Unsay;
use crate::lower::layout::OneAgg;
use crate::lower::record::{Asked, Said, Say};
use crate::lower::{Cx, FuncId, LkMode, Work};
use crate::vir::{
    AggId, Const, DebugTyId, ExternId, Function, Intrinsic, NewIds, StaticData, StaticId, STR_AGG,
};

/// Another context of the program, and what of it has a number here.
pub(in crate::lower) struct Beside<'h> {
    from: Cx<'h>,
    asked: FxHashMap<FuncId, Asked>,
    /// The types of the pass's start: numbered alike.
    common: usize,
    works: FxHashMap<FuncId, Work>,
    /// The functions made later in a pass than their first request (any_iface.rs, fn_shapes.rs).
    late: rustc_hash::FxHashSet<FuncId>,
    kinds: FxHashMap<StaticId, (&'static str, Said)>,
    tys: FxHashMap<TyId, TyId>,
    aggs: FxHashMap<AggId, AggId>,
    ones: FxHashMap<AggId, OneAgg>,
    debug: FxHashMap<DebugTyId, TyId>,
    funcs: FxHashMap<FuncId, FuncId>,
    /// `funcs` the other way.
    back: FxHashMap<FuncId, FuncId>,
    exts: FxHashMap<ExternId, ExternId>,
    statics: FxHashMap<StaticId, StaticId>,
    /// How it went (`VELT_LOWER_PROFILE`).
    asking: Duration,
    code: Duration,
    taken: usize,
    not: BTreeMap<String, usize>,
}

impl<'h> Beside<'h> {
    /// `from` lowered the pass that this context lowers, starting with `common` types; `asked`: what
    /// its functions asked and told.
    pub(in crate::lower) fn new(
        from: Cx<'h>,
        common: usize,
        asked: FxHashMap<FuncId, Asked>,
    ) -> Self {
        Beside {
            asked,
            common,
            works: (from.work_map.iter())
                .map(|(w, f)| (*f, w.clone()))
                .collect(),
            late: (from.iface_glues.iter().map(|g| g.0))
                .chain(from.fn_tables.iter().map(|g| g.0))
                .collect(),
            kinds: from.static_keys(),
            tys: FxHashMap::default(),
            aggs: [(STR_AGG, STR_AGG)].into_iter().collect(),
            ones: from.one_aggs().into_iter().collect(),
            debug: from.debug.as_ref().map(|d| d.keys()).unwrap_or_default(),
            funcs: FxHashMap::default(),
            back: FxHashMap::default(),
            exts: FxHashMap::default(),
            statics: FxHashMap::default(),
            asking: Duration::ZERO,
            code: Duration::ZERO,
            taken: 0,
            not: BTreeMap::new(),
            from,
        }
    }

    /// The code of `fid`, built for `work`, taken over from the other context; `None`: it is to be
    /// lowered here.
    pub(in crate::lower) fn take(
        &mut self,
        cx: &mut Cx,
        fid: FuncId,
        work: &Work,
    ) -> Option<Function> {
        // One nothing taken over asked for (the entry) is made of common types.
        let f = (self.back.get(&fid).copied()).or_else(|| self.from.work_map.get(work).copied());
        let done = match f {
            None => Err(Why::Asks("the function itself")),
            Some(f) => {
                self.funcs.insert(f, fid);
                self.back.insert(fid, f);
                self.take_it(cx, f, fid)
            }
        };
        match done {
            Ok(code) => {
                self.taken += 1;
                Some(code)
            }
            Err(why) => {
                *self.not.entry(format!("{why:?}")).or_default() += 1;
                None
            }
        }
    }

    fn take_it(&mut self, cx: &mut Cx, f: FuncId, fid: FuncId) -> Result<Function, Why> {
        // Its view loops are versioned from what its own lowering kept (deferred_versions.rs).
        if self.from.deferred.contains_key(&f) {
            return Err(Why::Own("view loops left for later"));
        }
        let start = Instant::now();
        let asked = self.asked.remove(&f).ok_or(Why::Own("no record"))?;
        let taken = cx.take_over(fid, &asked, true, self);
        self.asking += start.elapsed();
        taken?;
        let start = Instant::now();
        let mut code = self.from.funcs[f.0 as usize]
            .clone()
            .ok_or_else(|| Why::Code(String::new()))?;
        let mut here = Here {
            ids: self,
            cx,
            missing: String::new(),
        };
        let named = code.renumber(&mut here);
        let missing = here.missing;
        self.code += start.elapsed();
        named.map(|()| code).ok_or(Why::Code(missing))
    }

    /// What was taken over and what not, with the time (`VELT_LOWER_PROFILE`).
    pub(in crate::lower) fn report(&self, pass: usize, whole: Duration) {
        let ms = |d: Duration| d.as_secs_f64() * 1e3;
        let not: usize = self.not.values().sum();
        eprintln!(
            "velt-lower: pass {pass} beside: {} taken over, {not} not; {:.1} ms in all, {:.1} ms asking and telling, {:.1} ms code",
            self.taken,
            ms(whole),
            ms(self.asking),
            ms(self.code)
        );
        let mut why: Vec<_> = self.not.iter().collect();
        why.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        for (why, n) in why.into_iter().take(25) {
            eprintln!("velt-lower:   {n:>6} not: {why}");
        }
    }

    fn ty(&mut self, cx: &mut Cx, t: TyId) -> Option<TyId> {
        if (t.0 as usize) < self.common {
            return Some(t);
        }
        if let Some(&known) = self.tys.get(&t) {
            return Some(known);
        }
        let kind = self.from.types.kind(t).clone();
        // A placeholder means something in its own pass alone.
        if self.from.is_ph(t) {
            return None;
        }
        let mut all = true;
        let kind = velt_sema::map_children(&kind, &mut |x| {
            self.ty(cx, x).unwrap_or_else(|| {
                all = false;
                x
            })
        });
        let here = all.then(|| cx.types.intern(kind))?;
        self.tys.insert(t, here);
        Some(here)
    }

    fn func(&mut self, cx: &mut Cx, f: FuncId) -> Option<FuncId> {
        if let Some(&known) = self.funcs.get(&f) {
            return Some(known);
        }
        if self.from.shapes.insts.contains_key(&f) {
            return None;
        }
        let work = self.works.get(&f)?.clone();
        let work = Work::unsay(&self.here(cx, &work.say())?)?;
        let here = match &work {
            Work::Glue(g, t) if self.late.contains(&f) => cx.late_glue(*g, *t),
            _ if self.late.contains(&f) => return None,
            _ => cx.func_in_mode(work, LkMode::Plain),
        };
        self.funcs.insert(f, here);
        self.back.insert(here, f);
        Some(here)
    }

    fn agg(&mut self, cx: &mut Cx, a: AggId) -> Option<AggId> {
        if let Some(&known) = self.aggs.get(&a) {
            return Some(known);
        }
        let here = cx.one_agg(*self.ones.get(&a)?);
        self.aggs.insert(a, here);
        Some(here)
    }

    fn ext(&mut self, cx: &mut Cx, e: ExternId) -> Option<ExternId> {
        if let Some(&known) = self.exts.get(&e) {
            return Some(known);
        }
        let of = &self.from.externs[e.0 as usize];
        let plain = of.host.is_none() && of.c_abi.is_none();
        if !plain || self.from.extern_map.get(&of.symbol) != Some(&e) {
            return None;
        }
        let here = match cx.extern_map.get(&of.symbol) {
            Some(&here) => here,
            None => {
                let here = ExternId(cx.externs.len() as u32);
                cx.externs.push(of.clone());
                cx.extern_map.insert(of.symbol.clone(), here);
                here
            }
        };
        self.exts.insert(e, here);
        Some(here)
    }

    fn stat(&mut self, cx: &mut Cx, s: StaticId) -> Option<StaticId> {
        if let Some(&known) = self.statics.get(&s) {
            return Some(known);
        }
        let here = match self.kinds.get(&s).cloned() {
            Some((kind, key)) => {
                let key = self.here(cx, &key)?;
                cx.static_of(kind, &key)?
            }
            None => self.bytes(cx, s)?,
        };
        self.statics.insert(s, here);
        Some(here)
    }

    /// A static that is known by its contents.
    fn bytes(&mut self, cx: &mut Cx, s: StaticId) -> Option<StaticId> {
        let of = self.from.statics[s.0 as usize].clone();
        if !of.address_free || of.mutable.is_some() || of.symbol.is_some() || of.c_global {
            return None;
        }
        if of.relocs.is_empty() {
            return Some(cx.static_bytes(of.bytes, of.align));
        }
        let mut relocs = Vec::with_capacity(of.relocs.len());
        for (at, c) in &of.relocs {
            let c = match c {
                Const::Static(s) => Const::Static(self.stat(cx, *s)?),
                Const::Func(f) => Const::Func(self.func(cx, *f)?),
                Const::Extern(e) => Const::Extern(self.ext(cx, *e)?),
                _ => return None,
            };
            relocs.push((*at, c));
        }
        cx.statics.push(StaticData { relocs, ..of });
        Some(StaticId(cx.statics.len() as u32 - 1))
    }
}

impl Ids for Beside<'_> {
    fn here(&mut self, cx: &mut Cx, s: &Said) -> Option<Said> {
        Some(match s {
            Said::Ty(t) => Said::Ty(self.ty(cx, *t)?),
            Said::Agg(a) => Said::Agg(self.agg(cx, *a)?),
            Said::Func(f) => Said::Func(self.func(cx, *f)?),
            Said::List(l) => {
                Said::List((l.iter().map(|s| self.here(cx, s))).collect::<Option<_>>()?)
            }
            Said::Unsaid => return None,
            Said::Num(_)
            | Said::Def(_)
            | Said::Text(_)
            | Said::At(_)
            | Said::Content(_)
            | Said::Imp(_) => s.clone(),
        })
    }

    fn same(&mut self, cx: &mut Cx, was: &Said, now: &Said) -> bool {
        match (was, now) {
            (Said::Agg(a), Said::Agg(b)) => *self.aggs.entry(*a).or_insert(*b) == *b,
            (Said::Ty(a), Said::Ty(b)) => self.ty(cx, *a) == Some(*b),
            (Said::Func(a), Said::Func(b)) => {
                let known = *self.funcs.entry(*a).or_insert(*b);
                self.back.entry(known).or_insert(*a);
                known == *b
            }
            (Said::List(a), Said::List(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| self.same(cx, a, b))
            }
            (Said::Unsaid, _) => false,
            (a, b) => a == b,
        }
    }
}

/// What the code of a function there names, as here.
struct Here<'x, 'c, 'h, 'g> {
    ids: &'x mut Beside<'h>,
    cx: &'c mut Cx<'g>,
    /// What the first thing without a number is.
    missing: String,
}

impl NewIds for Here<'_, '_, '_, '_> {
    fn agg(&mut self, a: AggId) -> Option<AggId> {
        let here = self.ids.agg(self.cx, a);
        if here.is_none() {
            self.missing = format!("layout {}", self.ids.from.aggs[a.0 as usize].name);
        }
        here
    }

    fn func(&mut self, f: FuncId) -> Option<FuncId> {
        let here = self.ids.func(self.cx, f);
        if here.is_none() {
            self.missing = format!("function {:?}", self.ids.works.get(&f));
        }
        here
    }

    fn ext(&mut self, e: ExternId) -> Option<ExternId> {
        let here = self.ids.ext(self.cx, e);
        if here.is_none() {
            self.missing = format!("extern {}", self.ids.from.externs[e.0 as usize].symbol);
        }
        here
    }

    fn stat(&mut self, s: StaticId) -> Option<StaticId> {
        let here = self.ids.stat(self.cx, s);
        if here.is_none() {
            self.missing = match self.ids.kinds.get(&s) {
                Some((kind, _)) => format!("static {kind}"),
                None => "static without a kind".to_string(),
            };
        }
        here
    }

    fn debug_ty(&mut self, t: DebugTyId) -> Option<DebugTyId> {
        self.missing = "debug type".to_string();
        let of = *self.ids.debug.get(&t)?;
        let of = self.ids.ty(self.cx, of)?;
        Some(self.cx.debug_ty(of))
    }

    fn does(&mut self, i: Intrinsic) -> Option<()> {
        let Intrinsic::Math(op) = i else {
            return Some(());
        };
        let from = &self.ids.from;
        let e = *from.extern_map.get(op.symbol())?;
        self.ext(e).map(|_| ())
    }
}
