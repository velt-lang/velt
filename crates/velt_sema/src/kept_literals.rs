//! A save that changes literals alone (dev-warm-front-end.md step 3 "Literals alone"): the text or a
//! number in a function's body, the commonest edit of a program one looks at while writing it.
//!
//! The edited bodies are checked again as in any warm reload (`kept`). Where the result is the
//! body the running version was made from but for the values of literals nothing in the compiler
//! reads, the passes over the whole program would answer as they did: the finished program, which
//! the kept lowering holds, gets the new values ([`LiteralEdit::apply`]) instead of being made
//! again.
//!
//! **Which literals.** Strings and numbers whose value only the running program sees: an operand,
//! an argument of the program's own functions or of a function value, a value assigned, returned,
//! stored in an object or array, or printed; and a number given to a function of std's
//! (`setTimeout(run, 100)`). Not one the check or a pass may look at: a key (`o["x"]`, `"x" in o`),
//! an index, a pattern, a format, a text given to a function of std's. Such a literal, and everything
//! else of the body (its types, definitions and locals), must be as it was: two bodies
//! are compared by their whole `Debug` text, positions and the free literals left out. Two checks do
//! read the value of a free one, and are asked about both: is it the value a field has already
//! (`ownership::literals_tell`), and is it one a function of std's takes ([`std_passes`]).
//!
//! **Constants.** `const GAP = 18` is written into the code that reads it, by its check or by
//! lowering, so a save that changes it checks and lowers the bodies that name it again (`veltc`
//! `dev/edits/users.rs`). Its value is free where each of these reads the constant as it would a
//! free literal: not as a key, an index or a format. The value of one that is made (an object, a
//! call: `hir::is_made`) is the code of a function of its own, whose literals are free as any
//! function's.
//!
//! **Positions.** A literal of another length moves what follows it in the body: every position
//! in the old body is paired with the new body's, also in the names of hidden locals (`<chain@1204>`).

use rustc_hash::FxHashMap;

use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, Lit, Pat, Program, Stmt,
    StmtKind as S,
};
use crate::visit::VisitMut;

/// The bodies of some functions and of the closures in them, as their check left them, before the
/// passes that follow.
pub(crate) type Bodies = FxHashMap<DefId, Body>;

/// A function, or the value of a module constant or static field.
#[derive(Clone, Debug)]
pub(crate) enum Body {
    Fn(FnDef),
    Init(Expr),
}

impl Body {
    fn visit(&mut self, v: &mut impl VisitMut) {
        match self {
            Body::Fn(f) => crate::visit::block(&mut f.body.block, v),
            Body::Init(e) => crate::visit::expr(e, v),
        }
    }

    fn span(&self) -> Span {
        match self {
            Body::Fn(f) => f.span,
            Body::Init(e) => e.span,
        }
    }
}

/// A version made since the kept check.
#[derive(Clone, Default)]
pub(crate) struct Version {
    /// The bodies that differ from the kept check's, as checked.
    pub bodies: Bodies,
    /// Its diagnostics, where they aren't the kept check's.
    pub said: Option<velt_common::Diagnostics>,
}

impl Version {
    pub fn of(bodies: Bodies, said: &[velt_common::Diagnostic]) -> Version {
        Version {
            bodies,
            said: Some(said.to_vec()),
        }
    }
}

pub(crate) struct Versions {
    /// The one the finished program at hand is of; `None` when that isn't known.
    pub last: Option<Version>,
    /// That of the last reload, until it is taken in ([`KeptCheck::taken`]).
    pub next: Option<Version>,
    /// The numbers of the finished program at hand, and of the last reload's, until it is taken in.
    pub numbers: crate::kept_numbers::KeptNumbers,
    pub next_numbers: crate::kept_numbers::KeptNumbers,
    /// Why the last reload's edit isn't one of literals alone ([`Versions::edit`]).
    pub more_than_literals: Option<String>,
    /// Why the last reload's passes that keep answers went over the whole program
    /// ([`crate::kept_rules`]); `None`: they didn't.
    pub over_all: Option<String>,
}

impl Default for Versions {
    fn default() -> Self {
        Versions {
            last: Some(Version::default()),
            next: None,
            numbers: Default::default(),
            next_numbers: Default::default(),
            more_than_literals: None,
            over_all: None,
        }
    }
}

impl crate::KeptCheck {
    /// The version the last reload gave is the one the finished program at hand is of: what the
    /// next save is compared with ([`Reloaded::Literals`]).
    pub fn taken(&self) {
        let mut versions = self.versions.borrow_mut();
        versions.last = versions.next.take();
        versions.numbers = std::mem::take(&mut versions.next_numbers);
    }

    /// Why the last reload that made a program inferred the modes of the whole of it; `None`: only of
    /// the edited functions and those they change.
    pub fn over_the_whole_program(&self) -> Option<String> {
        self.versions.borrow().over_all.clone()
    }

    /// What of the last reload's edit was more than literals, when it was asked for one of literals
    /// alone and made the program instead.
    pub fn more_than_literals(&self) -> Option<String> {
        self.versions.borrow().more_than_literals.clone()
    }
}

impl Versions {
    /// The edit from the version with the bodies `last` to the one with `next`, checked in `cx`, a
    /// copy of `kept`, if it is one of literals alone; otherwise what says it isn't. `gpu`: `kept`'s.
    pub(crate) fn edit(
        kept: &Ctx,
        cx: &Ctx,
        last: &Bodies,
        next: &Bodies,
        gpu: &GpuCode,
    ) -> Result<LiteralEdit, String> {
        // A function edited in one of the two versions alone is the kept check's in the other.
        let with_kept = |of: &Bodies, other: &Bodies| {
            let missing: Vec<DefId> = (other.keys().copied())
                .filter(|d| !of.contains_key(d) && kept.defs.get(d.0 as usize).is_some())
                .collect();
            let mut all = bodies(kept, missing)?;
            all.extend(of.iter().map(|(d, f)| (*d, f.clone())));
            Some(all)
        };
        let none = "an edited function has no body";
        let old = with_kept(last, next).ok_or(none)?;
        let new = with_kept(next, last).ok_or(none)?;
        // What the code of the graphics card is made of is the kept check's while no function of it
        // was edited since.
        let of_gpu = |(d, f): (&DefId, &Body)| gpu.has(*d, f.span());
        let gone = |d: &DefId| match kept.defs.get(d.0 as usize) {
            Some(Some(Def::Fn(f))) => gpu.has(*d, f.span),
            _ => false,
        };
        let edited = old.iter().any(of_gpu) || old.keys().any(gone);
        let now;
        let gpu = match edited {
            true => {
                now = GpuCode::of(cx);
                &now
            }
            false => gpu,
        };
        between(cx, &old, &new, kept.ty.table.len(), gpu)
    }
}

/// What a save that changes literals alone changes of the finished program.
pub struct LiteralEdit {
    /// The edited functions and the closures in them.
    fns: Vec<DefId>,
    spans: FxHashMap<Span, Span>,
    /// By where it was and the value it had.
    lits: Vec<(Span, Lit, Lit)>,
    /// Where the edited functions were.
    at: FxHashMap<DefId, Span>,
}

/// The parts of a hidden local's name around the place in the source it is made for
/// (`<chain@1204>`, `<assign@88:0>`).
fn hidden_place(name: &str) -> Option<(&str, u32, &str)> {
    let at = name.starts_with('<').then(|| name.find('@')).flatten()? + 1;
    let digits = name[at..].find(|c: char| !c.is_ascii_digit())?;
    let place = name[at..at + digits].parse().ok()?;
    Some((&name[..at], place, &name[at + digits..]))
}

/// The bodies of `defs` in `cx`, with those of their closures; `None` when one has none.
pub(crate) fn bodies(cx: &Ctx, defs: impl IntoIterator<Item = DefId>) -> Option<Bodies> {
    let mut out = Bodies::default();
    let mut todo: Vec<DefId> = defs.into_iter().collect();
    while let Some(d) = todo.pop() {
        if out.contains_key(&d) {
            continue;
        }
        let mut closure = |e: &Expr| {
            if let E::Closure(c) = e.kind {
                todo.push(c);
            }
        };
        let body = match (cx.defs.get(d.0 as usize)?, &cx.info[d.0 as usize]) {
            (Some(Def::Fn(f)), _) => {
                crate::visit_ref::exprs(&f.body.block, &mut closure);
                Body::Fn(f.clone())
            }
            (_, DefInfo::Global(g)) => {
                let e = g.init.as_ref()?;
                crate::visit_ref::exprs_in(e, &mut closure);
                Body::Init(e.clone())
            }
            _ => return None,
        };
        out.insert(d, body);
    }
    Some(out)
}

/// Is one of the diagnostics `said` about code in one of the `places`? An edit of literals alone there
/// gives it anew, while it leaves those of the code around as they were.
pub(crate) fn said_in(said: &[velt_common::Diagnostic], places: &[Span]) -> bool {
    let inside =
        |s: &Span| (places.iter()).any(|p| p.file == s.file && p.lo <= s.lo && s.hi <= p.hi);
    said.iter()
        .any(|d| d.labels.iter().any(|l| inside(&l.span)))
}

/// The `@gpu` functions of a program and what they may call and read. `gpuCode`'s text of them is
/// printed from their bodies into the finished program, literals and all, and the check of that code
/// reads the values. The definitions a body names, also those of the constants it reads, are at
/// least the ones that text is made of (`gpu/build/call.rs`).
pub(crate) struct GpuCode {
    defs: rustc_hash::FxHashSet<DefId>,
    /// Where the functions are: a definition may have copies of one source.
    places: rustc_hash::FxHashSet<Span>,
}

impl GpuCode {
    pub(crate) fn of(cx: &Ctx) -> GpuCode {
        let mut found = GpuCode {
            defs: Default::default(),
            places: Default::default(),
        };
        let mut todo = cx.gpu.marked.clone();
        while let Some(d) = todo.pop() {
            // std names no function of the program: those it is given are named where it is called.
            let std = (cx.try_fn(d)).is_some_and(|f| cx.modules[f.module].is_std);
            if std || !found.defs.insert(d) {
                continue;
            }
            let text = match (cx.defs.get(d.0 as usize), cx.info.get(d.0 as usize)) {
                (Some(Some(Def::Fn(f))), _) => {
                    found.places.insert(f.span);
                    format!("{f:?}")
                }
                (_, Some(DefInfo::Global(g))) => format!("{:?}", g.init),
                _ => continue,
            };
            todo.extend(text.split("DefId(").skip(1).filter_map(|n| {
                let (n, _) = n.split_once(')')?;
                n.parse().ok().map(DefId)
            }));
        }
        found
    }

    fn has(&self, d: DefId, at: Span) -> bool {
        self.defs.contains(&d) || self.places.contains(&at)
    }
}

/// The edit that makes the finished program of `old` that of `new` (the same functions' bodies as
/// checked, `Ctx` `cx`), if they differ in free literals alone. `types`: the types the kept check
/// has; one with a higher number may be another in each check. `gpu`: that of `new`. `Err`: the first
/// thing that differs otherwise, for `velt dev -v`.
fn between(
    cx: &Ctx,
    old: &Bodies,
    new: &Bodies,
    types: usize,
    gpu: &GpuCode,
) -> Result<LiteralEdit, String> {
    let name = |d: DefId| match &cx.info[d.0 as usize] {
        DefInfo::Fn(f) => f.name.clone(),
        DefInfo::Global(g) => g.name.clone(),
        _ => String::new(),
    };
    if old.len() != new.len() {
        return Err("other closures".into());
    }
    let mut edit = LiteralEdit {
        fns: vec![],
        spans: FxHashMap::default(),
        lits: vec![],
        at: old.iter().map(|(d, f)| (*d, f.span())).collect(),
    };
    // The functions of which a value or a position is another.
    let mut changed: Vec<(DefId, Span)> = vec![];
    // The constants whose value is another, and where the bodies read one: how often, and how
    // often freely.
    let mut values = rustc_hash::FxHashSet::default();
    let mut reads: FxHashMap<DefId, (usize, usize)> = FxHashMap::default();
    for (d, a) in old {
        let f = (new.get(d)).ok_or_else(|| format!("`{}` was replaced", name(*d)))?;
        let shape =
            |f| Shape::of(cx, f, types).ok_or_else(|| format!("`{}` has a new type", name(*d)));
        let (a, b) = (shape(a)?, shape(f)?);
        if a.text != b.text {
            return Err(format!(
                "`{}`: {}",
                name(*d),
                first_difference(&a.text, &b.text)
            ));
        }
        if a.spans.len() != b.spans.len() || a.lits.len() != b.lits.len() {
            return Err(format!("`{}` has more or fewer literals", name(*d)));
        }
        if a.spans != b.spans || a.lits != b.lits {
            changed.push((*d, f.span()));
        }
        if a.lits != b.lits {
            let was = &old[d];
            if std_passes(cx, was) != std_passes(cx, f) {
                return Err(format!(
                    "`{}`: a call of std's fails or no longer does",
                    name(*d)
                ));
            }
            if let (Body::Fn(was), Body::Fn(now)) = (was, f) {
                let edited = new.iter().filter_map(|(d, b)| match b {
                    Body::Fn(f) => Some((*d, f)),
                    Body::Init(_) => None,
                });
                if crate::ownership::literals_tell(cx, *d, (was, now), edited) {
                    return Err(format!(
                        "`{}` gives a field the value it has, or no longer",
                        name(*d)
                    ));
                }
            }
        }
        if matches!(f, Body::Init(e) if !crate::hir::is_made(e)) && a.lits != b.lits {
            values.insert(*d);
        }
        for d in &b.read {
            reads.entry(*d).or_default().0 += 1;
        }
        for d in &b.read_freely {
            reads.entry(*d).or_default().1 += 1;
        }
        for (x, y) in a.spans.into_iter().zip(b.spans) {
            if *edit.spans.entry(x).or_insert(y) != y {
                return Err(format!("`{}`: one place became two", name(*d)));
            }
        }
        for ((at, x), (_, y)) in a.lits.into_iter().zip(b.lits) {
            if std::mem::discriminant(&x) != std::mem::discriminant(&y) {
                return Err(format!("`{}`: a literal of another kind", name(*d)));
            }
            match edit.lits.iter().find(|(s, l, _)| *s == at && *l == x) {
                Some((.., z)) if *z != y => {
                    return Err(format!("`{}`: one literal became two", name(*d)))
                }
                Some(_) => {}
                None => edit.lits.push((at, x, y)),
            }
        }
        edit.fns.push(*d);
    }
    // A constant's value stands where the constant is read (module docs).
    let told = |d: &DefId| reads.get(d).is_some_and(|(all, freely)| all != freely);
    if let Some(d) = values.iter().copied().find(|d| told(d)) {
        return Err(format!("the compiler reads the value of `{}`", name(d)));
    }
    if let Some(&(d, _)) = changed.iter().find(|&&(d, at)| gpu.has(d, at)) {
        return Err(format!("`{}` is code of the graphics card", name(d)));
    }
    edit.lits.retain(|(_, x, y)| x != y);
    edit.fns.sort_unstable();
    Ok(edit)
}

/// Of each call of a function of std's that fails for some numbers alone (`(1.5).toFixed(200)`), in
/// order: do its own pass? A constant whose value calls it is evaluated where it is read only then
/// (`body::pure_init`).
fn std_passes(cx: &Ctx, b: &Body) -> Vec<bool> {
    use crate::body::pure_hooks::{literal_args, of_std_call};
    let mut out = vec![];
    let mut call = |e: &Expr| {
        if let E::Call {
            callee: Callee::Def(d, _),
            args,
        } = &e.kind
        {
            out.extend(of_std_call(cx, *d, &literal_args(args)));
        }
    };
    match b {
        Body::Fn(f) => crate::visit_ref::exprs(&f.body.block, &mut call),
        Body::Init(e) => crate::visit_ref::exprs_in(e, &mut call),
    }
    out
}

/// The text of `a` and of `b` around where they part.
fn first_difference(a: &str, b: &str) -> String {
    const SHOWN: usize = 40;
    let same = (a.char_indices().zip(b.chars())).find(|((_, x), y)| x != y);
    let at = same.map_or(a.len().min(b.len()), |((i, _), _)| i);
    let around = |s: &str| -> String {
        let from = (at.saturating_sub(SHOWN)..=at).find(|&i| s.is_char_boundary(i));
        s[from.unwrap_or(0)..].chars().take(2 * SHOWN).collect()
    };
    format!("`{}` was `{}`", around(b), around(a))
}

/// What a reload gives (`KeptCheck::reload_reparsed`).
pub enum Reloaded {
    /// The program, checked and finished, with its diagnostics.
    Program(Box<Program>, velt_common::Diagnostics),
    /// The edit changes literals alone: what it changes of the last version's finished program, and
    /// the program's diagnostics.
    Literals(LiteralEdit, velt_common::Diagnostics),
}

impl LiteralEdit {
    /// In the numbers of the finished program, `defs` by the check's.
    pub(crate) fn number(&mut self, defs: &[DefId]) {
        let of = |d: DefId| defs.get(d.0 as usize).copied().unwrap_or(d);
        self.fns.iter_mut().for_each(|d| *d = of(*d));
        self.fns.sort_unstable();
        self.at = (self.at.drain()).map(|(d, s)| (of(d), s)).collect();
    }

    /// The name `name` of a local of a function that was at `was`, which has the place it is made for
    /// in it ([`hidden_place`]), as the new body has it. `None`: the edit moved that place, and it
    /// is not known where.
    fn renamed(&self, name: &str, was: Span) -> Option<String> {
        let Some((head, lo, tail)) = hidden_place(name) else {
            return Some(name.to_string());
        };
        let place = Span { lo, hi: lo, ..was };
        let now = match self.spans.get(&place) {
            Some(now) => now.lo,
            // One a pass made, not the check.
            None => {
                let starts = |(s, _): &(&Span, &Span)| s.file == was.file && s.lo == lo;
                let mut found = self.spans.iter().filter(starts).map(|(_, n)| n.lo);
                match found.next() {
                    Some(now) => found.all(|n| n == now).then_some(now)?,
                    None if was.lo <= lo && lo < was.hi => return None,
                    None => lo,
                }
            }
        };
        Some(format!("{head}{now}{tail}"))
    }

    /// Gives the finished program `p` the new values and positions. `Err`, and `p` as it was: it
    /// does not have the literals where the bodies had them (a pass copied or folded one).
    pub fn apply(&self, p: &mut Program) -> Result<(), String> {
        let mut done = vec![];
        for &d in &self.fns {
            let body = match p.defs.get(d.0 as usize) {
                Some(Def::Fn(f)) => Body::Fn(f.clone()),
                Some(Def::Global(g)) => Body::Init(g.init.clone()),
                _ => return Err("an edited function is gone from the program".into()),
            };
            done.push((d, body));
        }
        let mut put = Put {
            edit: self,
            found: vec![0; self.lits.len()],
        };
        for (_, f) in &mut done {
            if let Body::Fn(f) = f {
                let was = f.span;
                put.span(&mut f.span);
                for l in &mut f.body.locals {
                    put.span(&mut l.span);
                    l.name = (self.renamed(&l.name, was)).ok_or("a hidden name was left")?;
                }
            }
            f.visit(&mut put);
        }
        if put.found.contains(&0) {
            return Err("a changed literal is not in the finished program".into());
        }
        // Every position is one of the new bodies': none was left that the edit moved.
        let new: rustc_hash::FxHashSet<&Span> = self.spans.values().collect();
        for (_, f) in &done {
            let (_, spans) = cut_spans(&format!("{f:?}")).ok_or("a position reads otherwise")?;
            let stale = |s: &Span| self.spans.get(s).is_some_and(|n| n != s) && !new.contains(s);
            if spans.iter().any(stale) {
                return Err("a position the edit moved was left".into());
            }
        }
        // A function made for all uses of one kind (`any as () => string`) has the place of its first
        // one, which may be in an edited body.
        for (i, def) in p.defs.iter_mut().enumerate() {
            let Def::Fn(f) = def else { continue };
            let edited = |i: usize| self.fns.binary_search(&DefId(i as u32)).is_ok();
            if self.spans.contains_key(&f.span) && !edited(i) {
                put.span(&mut f.span);
                f.body.locals.iter_mut().for_each(|l| put.span(&mut l.span));
                crate::visit::block(&mut f.body.block, &mut put);
            }
        }
        for (d, f) in done {
            match (&mut p.defs[d.0 as usize], f) {
                (Def::Global(g), Body::Init(e)) => g.init = e,
                (at, Body::Fn(f)) => *at = Def::Fn(f),
                _ => {}
            }
        }
        let moved = |s: &Span| self.spans.get(s).copied().unwrap_or(*s);
        if p.fn_shapes.keys().any(|s| moved(s) != *s) {
            p.fn_shapes = (p.fn_shapes.drain()).map(|(s, x)| (moved(&s), x)).collect();
        }
        for places in [&mut p.super_calls, &mut p.throwing_ops, &mut p.tested_reads] {
            *places = places.iter().map(moved).collect();
        }
        let orders = p.literal_orders.iter_mut().map(|(s, _)| s);
        let arrows = p.arrow_defaults.iter_mut().map(|(s, ..)| s);
        for (d, (_, all)) in &mut p.closure_changes {
            if let (true, Some(was)) = (self.fns.contains(d), self.at.get(d)) {
                for (name, _) in all {
                    if let Some(now) = self.renamed(name, *was) {
                        *name = now;
                    }
                }
            }
        }
        // Where a closure changes what it captured, which an error at run time says.
        let changes = p.closure_changes.values_mut().flat_map(|(_, all)| all);
        let changes = changes.map(|(_, s)| s);
        let casts = p.object_views.casts.iter_mut();
        let casts = casts.chain(&mut p.object_views.strings);
        for s in orders.chain(arrows).chain(casts).chain(changes) {
            *s = moved(s);
        }
        Ok(())
    }
}

/// Puts the new values and positions into a finished body.
struct Put<'a> {
    edit: &'a LiteralEdit,
    /// How often each changed literal was found.
    found: Vec<usize>,
}

impl Put<'_> {
    fn span(&self, s: &mut Span) {
        if let Some(n) = self.edit.spans.get(s) {
            *s = *n;
        }
    }
}

impl VisitMut for Put<'_> {
    fn block(&mut self, b: &mut Block) {
        self.span(&mut b.span);
    }

    fn stmt(&mut self, s: &mut Stmt) {
        self.span(&mut s.span);
    }

    fn expr(&mut self, e: &mut Expr) {
        if let E::Lit(l) = &mut e.kind {
            let changed = (self.edit.lits.iter()).position(|(at, x, _)| *at == e.span && x == l);
            if let Some(i) = changed {
                self.found[i] += 1;
                *l = self.edit.lits[i].2.clone();
            }
        }
        self.span(&mut e.span);
    }

    fn pat(&mut self, p: &mut Pat) {
        self.span(&mut p.span);
    }
}

/// A body apart from its free literals and positions, which are listed in its order.
struct Shape {
    text: String,
    spans: Vec<Span>,
    lits: Vec<(Span, Lit)>,
    /// The module variables it reads, one entry for each time, and those it reads where a literal
    /// would be free.
    read: Vec<DefId>,
    read_freely: Vec<DefId>,
}

impl Shape {
    /// `None` when it names a type not among the first `types`.
    fn of(cx: &Ctx, f: &Body, types: usize) -> Option<Shape> {
        let mut f = f.clone();
        let mut read = vec![];
        let mut reads = |e: &Expr| {
            if let E::Global(d) = e.kind {
                read.push(d);
            }
        };
        match &f {
            Body::Fn(f) => crate::visit_ref::exprs(&f.body.block, &mut reads),
            Body::Init(e) => crate::visit_ref::exprs_in(e, &mut reads),
        }
        let mut free = Free {
            cx,
            lits: vec![],
            read: vec![],
            numbers: false,
        };
        match &mut f {
            Body::Fn(f) => {
                if let Some(v) = &mut f.body.block.value {
                    free.take(v);
                }
                crate::visit::block(&mut f.body.block, &mut free);
            }
            // Its own value too: the bodies that read it are in the edit (`Shape::read_freely`).
            Body::Init(e) => {
                free.take(e);
                crate::visit::expr(e, &mut free);
            }
        }
        let (lits, read_freely) = (free.lits, free.read);
        // The names of hidden locals have a position in them.
        let mut named = vec![];
        if let Body::Fn(f) = &mut f {
            for l in &mut f.body.locals {
                if let Some((head, lo, tail)) = hidden_place(&l.name) {
                    named.push(Span {
                        lo,
                        hi: lo,
                        ..f.span
                    });
                    l.name = format!("{head}{tail}");
                }
            }
        }
        let (text, mut spans) = cut_spans(&format!("{f:?}"))?;
        spans.extend(named);
        let known = |n: &str| {
            let end = n.find(')')?;
            Some(n[..end].parse::<usize>().ok()? < types)
        };
        let all = text.split("TyId(").skip(1).all(|n| known(n) == Some(true));
        all.then_some(Shape {
            text,
            spans,
            lits,
            read,
            read_freely,
        })
    }
}

/// `text`, `Debug` output, without its positions, and these in order.
fn cut_spans(text: &str) -> Option<(String, Vec<Span>)> {
    const START: &str = "Span { file: FileId(";
    let (mut out, mut spans) = (String::with_capacity(text.len()), vec![]);
    let mut rest = text;
    while let Some(at) = rest.find(START) {
        out.push_str(&rest[..at]);
        out.push('@');
        let (span, after) = rest[at + START.len()..].split_once(" }")?;
        let (file, span) = span.split_once("), lo: ")?;
        let (lo, hi) = span.split_once(", hi: ")?;
        spans.push(Span {
            file: velt_common::FileId(file.parse().ok()?),
            lo: lo.parse().ok()?,
            hi: hi.parse().ok()?,
        });
        rest = after;
    }
    out.push_str(rest);
    Some((out, spans))
}

/// Lists the free literals (module docs) of a body and blanks them.
struct Free<'a, 'm> {
    cx: &'a Ctx<'m>,
    lits: Vec<(Span, Lit)>,
    /// The module variables read where a literal would be free.
    read: Vec<DefId>,
    /// Only numbers are free where it is ([`Self::numbers`]).
    numbers: bool,
}

impl Free<'_, '_> {
    /// `e` is a value only the running program sees: takes the literal it is, or gives.
    fn take(&mut self, e: &mut Expr) {
        match &mut e.kind {
            E::Lit(Lit::Str(_)) | E::Global(_) if self.numbers => {}
            // A program that has this text anywhere is another one (`names_cause`).
            E::Lit(Lit::Str(s)) if s == crate::names_cause::CAUSE => {}
            E::Lit(l @ (Lit::Int(_) | Lit::Float(_) | Lit::Str(_))) => {
                let blank = match l {
                    Lit::Int(_) => Lit::Int(0),
                    Lit::Float(_) => Lit::Float(0.0),
                    _ => Lit::Str(String::new()),
                };
                self.lits.push((e.span, std::mem::replace(l, blank)));
            }
            E::Global(d) => self.read.push(*d),
            // As a member of a union (a text among an element's children).
            E::Variant { args, .. } => args.iter_mut().for_each(|x| self.take(x)),
            E::WrapSome(x)
            | E::Upcast(x)
            | E::ToDyn { expr: x, .. }
            | E::Cast(x)
            | E::Unary { expr: x, .. } => self.take(x),
            E::If { then, els, .. } => {
                self.take(then);
                self.take(els);
            }
            // `??` among them.
            E::Match { arms, .. } => arms.iter_mut().for_each(|a| self.take(&mut a.body)),
            E::Block(Block { value: Some(x), .. }) => self.take(x),
            _ => {}
        }
    }

    /// Is `d` a function of std's whose arguments nothing after the check reads a number of, but
    /// whether it is in the range the function takes ([`std_passes`])? What the check makes of one is
    /// in the body, which is compared. The passes after it read numbers as an
    /// index and as what an intrinsic is given, and texts anywhere: a name, a key, a format.
    fn numbers(&self, d: DefId) -> bool {
        self.cx.try_fn(d).is_some_and(|f| {
            let std = self.cx.modules[f.module].is_std;
            std && f.intrinsic.is_none() && f.kind != crate::defs::FnKind::Extern
        })
    }

    /// Does nothing in the compiler read the arguments of a call of `d`? Not true of std's
    /// functions, some of which are given keys, names and formats.
    fn own(&self, d: DefId) -> bool {
        self.cx.try_fn(d).is_some_and(|f| {
            let m = &self.cx.modules[f.module];
            !m.is_std && !self.cx.is_generated_module(f.module)
        })
    }
}

impl VisitMut for Free<'_, '_> {
    fn stmt(&mut self, s: &mut Stmt) {
        if let S::Let { init: Some(e), .. } | S::Return(Some(e)) = &mut s.kind {
            self.take(e);
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        match &mut e.kind {
            E::Binary { lhs, rhs, .. } => {
                self.take(lhs);
                self.take(rhs);
            }
            E::Assign { value, .. } | E::CompoundAssign { value, .. } => self.take(value),
            E::Call { callee, args } => {
                self.numbers = matches!(callee, Callee::Def(d, _) if self.numbers(*d));
                let free = match callee {
                    _ if self.numbers => true,
                    Callee::Def(d, _) => self.own(*d),
                    Callee::Intrinsic(i) => match i {
                        Intrinsic::StrConcat
                        | Intrinsic::ToString
                        | Intrinsic::TemplateToString
                        | Intrinsic::ConcatToString => true,
                        // A first argument with a `%` is a format, whose shape is compiled.
                        Intrinsic::Print | Intrinsic::PrintErr => !args
                            .iter()
                            .any(|a| matches!(&a.kind, E::Lit(Lit::Str(s)) if s.contains('%'))),
                        _ => false,
                    },
                    // Whatever function it is runs as any other's body does: what the compiler does
                    // itself, reading what it is given, is no value (`body/expr/fn_refs.rs`), and a
                    // function of std's that a call by its name treats so has a body as a value.
                    Callee::Indirect(_) => true,
                    _ => false,
                };
                if free {
                    args.iter_mut().for_each(|a| self.take(a));
                }
                self.numbers = false;
            }
            E::AdtLit { fields: xs, .. }
            | E::ArrayLit(xs)
            | E::Tuple(xs)
            | E::Variant { args: xs, .. } => xs.iter_mut().for_each(|x| self.take(x)),
            E::New { def, args, .. } => {
                let ctor = self.cx.adt(*def).and_then(|a| a.ctor);
                if ctor.is_some_and(|c| self.own(c)) {
                    args.iter_mut().for_each(|a| self.take(a));
                }
            }
            _ => {}
        }
    }
}
