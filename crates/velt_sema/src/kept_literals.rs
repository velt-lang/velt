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
//! are compared by their whole `Debug` text, positions and the free literals left out. The order an object literal
//! writes its keys in no body says, so that is compared too (`crate::kept_orders`). Two checks do
//! read the value of a free one, and are asked about both: is it the value a field has already
//! (`ownership::literals_tell`), and is it one a function of std's takes ([`std_passes`]).
//!
//! **Plain expressions.** Where more than literals differs, the bodies are compared again without their plain
//! expressions too (`crate::kept_plain`): conditions, sums and comparisons of variables and fields.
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
use crate::hir::{Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Lit, Pat, Program, Stmt};
use crate::kept_orders::{place_and_order, Orders, OwnOrders};
use crate::kept_plain::{self as plain, Captured, Changed, Given};
use crate::kept_shape::{cut_spans, Shape};
use crate::kept_versions::Versions;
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
    /// The orders its literals write their keys in, where they may be others than the kept check's.
    orders: Option<Orders>,
}

impl Version {
    /// The version with `bodies`, checked in `cx`, whose diagnostics are `said`.
    pub fn of(cx: &Ctx, bodies: Bodies, said: &[velt_common::Diagnostic]) -> Version {
        Version {
            bodies,
            said: Some(said.to_vec()),
            orders: Some(Orders::of(cx)),
        }
    }

    pub fn with_said(mut self, said: &[velt_common::Diagnostic]) -> Version {
        self.said = Some(said.to_vec());
        self
    }
}

impl Versions {
    /// The edit from the version `last` to the one with the bodies `next`, checked in `cx`, a
    /// copy of `kept`, if it is one of literals alone; otherwise what says it isn't. `gpu`: `kept`'s.
    pub(crate) fn edit(
        kept: &Ctx,
        cx: &Ctx,
        last: &Version,
        next: &Bodies,
        gpu: &GpuCode,
    ) -> Result<LiteralEdit, String> {
        let orders = last.orders.clone().unwrap_or_else(|| Orders::of(kept));
        let last = &last.bodies;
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
        let mut edit = between(cx, &old, &new, kept.ty.table.len(), gpu)?;
        let now = Orders::of(cx);
        let same = orders.types == now.types
            || !edit.given.is_empty()
                && crate::generated::same_orders(cx, &orders.types, &now.types);
        edit.orders = orders.others(&now, &edit.spans);
        // A literal with a field more or less writes its keys in another order for that.
        let of_given = |(s, _): &(Span, Vec<u32>)| {
            (edit.given.iter().flat_map(|(_, all)| all)).any(|(_, now)| now.literal == *s)
        };
        let mut others = edit.orders.gone.iter().chain(&edit.orders.come);
        match same && others.all(of_given) {
            true => Ok(edit),
            false => Err("the order a literal writes its keys in".into()),
        }
    }
}

/// What a save that changes literals alone changes of the finished program.
pub struct LiteralEdit {
    /// The edited functions and the closures in them.
    fns: Vec<DefId>,
    spans: FxHashMap<Span, Span>,
    /// By where it was and the value it had.
    lits: Vec<(Span, Lit, Lit)>,
    /// The functions and constants that hold another value.
    values: Vec<DefId>,
    /// The plain expressions that are others, by function, and the names of its variables, by number.
    plain: Vec<(DefId, Vec<String>, Vec<Changed>)>,
    /// The plain values of optional fields of literals that are others, by function, before and after.
    given: Vec<(DefId, Vec<(Given, Given)>)>,
    orders: OwnOrders,
    /// Where the edited functions were.
    at: FxHashMap<DefId, Span>,
}

/// The parts of a hidden local's name around the place in the source it is made for
/// (`<chain@1204>`, `<assign@88:0>`).
pub(crate) fn hidden_place(name: &str) -> Option<(&str, u32, &str)> {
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
        values: vec![],
        plain: vec![],
        given: vec![],
        orders: OwnOrders::default(),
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
        let shape = |f, plain| {
            Shape::of(cx, f, types, plain).ok_or_else(|| format!("`{}` has a new type", name(*d)))
        };
        let was = a;
        let (mut a, mut b) = (shape(was, false)?, shape(f, false)?);
        if a.text != b.text {
            // What differs then is what is said.
            (a, b) = (shape(was, true)?, shape(f, true)?);
        }
        if a.text != b.text {
            return Err(format!(
                "`{}`: {}",
                name(*d),
                first_difference(&a.text, &b.text)
            ));
        }
        if a.spans.len() != b.spans.len()
            || a.lits.len() != b.lits.len()
            || a.plain.len() != b.plain.len()
            || a.given.len() != b.given.len()
        {
            return Err(format!("`{}` has more or fewer literals", name(*d)));
        }
        let said = |why| format!("`{}`: {why}", name(*d));
        let given = given_changes(cx, (was, f), (&mut a, &mut b)).map_err(said)?;
        let others = plain_changes(cx, (was, f), (&mut a, &mut b)).map_err(said)?;
        if a.spans != b.spans || a.lits != b.lits || !others.is_empty() || !given.is_empty() {
            changed.push((*d, f.span()));
        }
        // (A literal that only stands elsewhere is the same value.)
        let other = |((_, x), (_, y)): (&(Span, Lit), &(Span, Lit))| x != y;
        if a.lits.iter().zip(&b.lits).any(other) || !others.is_empty() || !given.is_empty() {
            edit.values.push(*d);
        }
        if a.lits != b.lits || !others.is_empty() {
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
        if let (false, Body::Fn(f)) = (others.is_empty(), f) {
            let names = f.body.locals.iter().map(|l| l.name.clone()).collect();
            edit.plain.push((*d, names, others));
        }
        if !given.is_empty() {
            edit.given.push((*d, given));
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

/// The plain values of optional fields of literals that are others, as [`plain_changes`] gives the expressions.
fn given_changes(
    cx: &Ctx,
    (was, now): (&Body, &Body),
    (a, b): (&mut Shape, &mut Shape),
) -> Result<Vec<(Given, Given)>, String> {
    let both: Vec<_> = (a.given.drain(..).zip(b.given.drain(..))).collect();
    let mut out = vec![];
    for (x, y) in both {
        if !x.is_of(&y) {
            return Err("another literal".into());
        }
        let same = match (plain::inside(&x.value), plain::inside(&y.value)) {
            (Some(x), Some(y)) => plain::untouched(x, y),
            (None, None) => true,
            _ => false,
        };
        if same {
            a.spans.extend(plain::spans_of(&x.value));
            b.spans.extend(plain::spans_of(&y.value));
            continue;
        }
        let (Body::Fn(was), Body::Fn(_)) = (was, now) else {
            return Err("another value of a constant".into());
        };
        let (old, new) = (plain::inside(&x.value), plain::inside(&y.value));
        if !Captured::of(cx, was).allow(cx, old, new) {
            return Err("a value given reads something else".into());
        }
        out.push((x, y));
    }
    Ok(out)
}

/// The plain expressions of `was` that are others in `now`, whose shapes `a` and `b` are; the places of those that
/// aren't go with the bodies' own.
fn plain_changes(
    cx: &Ctx,
    (was, now): (&Body, &Body),
    (a, b): (&mut Shape, &mut Shape),
) -> Result<Vec<Changed>, String> {
    let both: Vec<(Expr, Expr)> = (a.plain.drain(..).zip(b.plain.drain(..))).collect();
    let mut out = vec![];
    let mut captured = None;
    for (x, y) in both {
        if plain::untouched(&x, &y) {
            a.spans.extend(plain::spans_of(&x));
            b.spans.extend(plain::spans_of(&y));
            continue;
        }
        let (Body::Fn(was), Body::Fn(_)) = (was, now) else {
            return Err("another value of a constant".into());
        };
        let captured = captured.get_or_insert_with(|| Captured::of(cx, was));
        if !captured.allow(cx, Some(&x), Some(&y)) {
            return Err("an expression reads something else".into());
        }
        let noted = |s: &Span| cx.tested_reads.contains(s) || cx.super_calls.contains(s);
        if plain::spans_of(&y).iter().any(noted) {
            return Err("an expression that is tested as it runs".into());
        }
        if plain::throwing_reads(&y, |s| cx.throwing_ops.contains(s)).is_none() {
            return Err("an expression that can throw".into());
        }
        let mut throws = plain::spans_of(&y);
        throws.retain(|s| cx.throwing_ops.contains(s));
        a.spans.push(x.span);
        b.spans.push(y.span);
        out.push(Changed {
            was: x,
            now: y,
            throws,
        });
    }
    Ok(out)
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
    Literals(Box<LiteralEdit>, velt_common::Diagnostics),
}

impl LiteralEdit {
    /// In the numbers of the finished program, `defs` by the check's.
    pub(crate) fn number(&mut self, defs: &[DefId]) {
        let of = |d: DefId| defs.get(d.0 as usize).copied().unwrap_or(d);
        self.fns.iter_mut().for_each(|d| *d = of(*d));
        self.values.iter_mut().for_each(|d| *d = of(*d));
        self.fns.sort_unstable();
        self.at = (self.at.drain()).map(|(d, s)| (of(d), s)).collect();
        for (d, given) in &mut self.given {
            *d = of(*d);
            for (x, y) in given {
                (x.def, y.def) = (of(x.def), of(y.def));
            }
        }
        for (d, _, changed) in &mut self.plain {
            *d = of(*d);
            for c in changed {
                plain::number(&mut c.was, &of);
                plain::number(&mut c.now, &of);
            }
        }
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

    /// May one of its values name something, or be a format? What is live of std goes by such texts (`"toJSON"` as
    /// a key, `"call"` of an `any`, a `%o`), and by no other value.
    pub(crate) fn may_name(&self) -> bool {
        let named = |l: &Lit| matches!(l, Lit::Str(s) if crate::kept_again::may_name(s));
        let lits = (self.lits.iter()).any(|(_, x, y)| named(x) || named(y));
        lits || !self.plain.is_empty() || !self.given.is_empty()
    }

    /// The functions and constants of the finished program that hold another value.
    pub fn values(&self) -> &[DefId] {
        &self.values
    }

    /// The copies `p` has of the edited functions for calls that say which member of a union they pass
    /// (`crate::call_copies`), each with the function it is of. `done`: these as finished.
    fn copies(&self, p: &Program, done: &[(DefId, Body)]) -> Vec<(DefId, DefId)> {
        let mut out = vec![];
        for (d, def) in p.defs.present() {
            let Def::Fn(copy) = def else { continue };
            let Some(at) = copy.name.find(crate::call_copies::COPY) else {
                continue;
            };
            let of = done.iter().find(|(_, b)| {
                matches!(b, Body::Fn(f) if f.span == copy.span && f.name == copy.name[..at])
            });
            out.extend(of.map(|(of, _)| (d, *of)));
        }
        out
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
        let copies = self.copies(p, &done);
        for &(copy, _) in &copies {
            if let Some(Def::Fn(f)) = p.defs.get(copy.0 as usize) {
                done.push((copy, Body::Fn(f.clone())));
            }
        }
        // An edited function, and its copies.
        let each = |d: DefId| {
            let copies = copies.iter().filter(move |(_, of)| *of == d);
            std::iter::once(d).chain(copies.map(|(copy, _)| *copy))
        };
        let mut put = Put {
            edit: self,
            found: vec![0; self.lits.len()],
        };
        let mut new_plain = vec![];
        // Where the plain expressions could throw, and can.
        let (mut threw, mut throws): (Vec<Span>, Vec<Span>) = (vec![], vec![]);
        for (of, given) in &self.given {
            let of = *of;
            for d in each(of) {
                let body = done.iter_mut().find(|(x, _)| *x == d);
                let Some((_, Body::Fn(f))) = body else {
                    return Err("an edited function is gone from the program".into());
                };
                plain::give(f, given, d != of, &mut new_plain)?;
            }
        }
        for (of, names, changed) in &self.plain {
            let of = *of;
            let noted = |s: &Span| p.super_calls.contains(s) || p.tested_reads.contains(s);
            if (changed.iter()).any(|c| plain::spans_of(&c.was).iter().any(noted)) {
                return Err("an expression was tested as it runs".into());
            }
            for c in changed {
                // The same reads can throw as could, or the function throws something else.
                let was = plain::throwing_reads(&c.was, |s| p.throwing_ops.contains(s));
                let now = plain::throwing_reads(&c.now, |s| c.throws.contains(s));
                if was.is_none() || was != now {
                    return Err("an expression throws otherwise".into());
                }
                let old = plain::spans_of(&c.was);
                threw.extend(old.into_iter().filter(|s| p.throwing_ops.contains(s)));
                throws.extend(&c.throws);
            }
            // (By a truth value that stands there a copy may be cut.)
            let truth = |c: &Changed| plain::says_truth(&c.was) || plain::says_truth(&c.now);
            if each(of).count() > 1 && changed.iter().any(truth) {
                return Err("a copy of the function may be cut by the expression".into());
            }
            for d in each(of) {
                let body = done.iter_mut().find(|(x, _)| *x == d);
                let Some((_, Body::Fn(f))) = body else {
                    return Err("an edited function is gone from the program".into());
                };
                plain::mark(f, names, changed, d != of, &mut new_plain)?;
            }
        }
        for (_, f) in &mut done {
            if let Body::Fn(f) = f {
                let was = f.span;
                put.span(&mut f.span);
                for l in &mut f.body.locals {
                    put.span(&mut l.span);
                    l.name = (self.renamed(&l.name, was)).ok_or("a hidden name was left")?;
                }
                (f.let_go.iter_mut()).for_each(|(at, _)| put.span(at));
            }
            f.visit(&mut put);
            f.visit(&mut plain::Unmark(&new_plain));
        }
        if put.found.contains(&0) {
            return Err("a changed literal is not in the finished program".into());
        }
        // Every position is one of the new bodies': none was left that the edit moved.
        let own: Vec<Span> = new_plain.iter().flat_map(plain::spans_of).collect();
        let new: rustc_hash::FxHashSet<&Span> = self.spans.values().chain(&own).collect();
        for (_, f) in &done {
            let (_, spans) = cut_spans(&format!("{f:?}")).ok_or("a position reads otherwise")?;
            let stale = |s: &Span| self.spans.get(s).is_some_and(|n| n != s) && !new.contains(s);
            if spans.iter().any(stale) {
                return Err("a position the edit moved was left".into());
            }
        }
        // A function made for all uses of one kind (`any as () => string`) has the place of its first
        // one, which may be in an edited body.
        let edited: rustc_hash::FxHashSet<DefId> = done.iter().map(|(d, _)| *d).collect();
        for (d, def) in p.defs.present_mut() {
            let Def::Fn(f) = def else { continue };
            if self.spans.contains_key(&f.span) && !edited.contains(&d) {
                put.span(&mut f.span);
                f.body.locals.iter_mut().for_each(|l| put.span(&mut l.span));
                crate::visit::block(&mut f.body.block, &mut put);
            }
        }
        for (d, f) in done {
            let at = p.defs.get_mut(d.0 as usize);
            match (at.expect("ICE: an edited body of an absent one"), f) {
                (Def::Global(g), Body::Init(e)) => g.init = e,
                (at, Body::Fn(f)) => *at = Def::Fn(f),
                _ => {}
            }
        }
        let moved = |s: &Span| self.spans.get(s).copied().unwrap_or(*s);
        if p.fn_shapes.keys().any(|s| moved(s) != *s) {
            p.fn_shapes = (p.fn_shapes.drain()).map(|(s, x)| (moved(&s), x)).collect();
        }
        p.throwing_ops.retain(|s| !threw.contains(s));
        for places in [&mut p.super_calls, &mut p.throwing_ops, &mut p.tested_reads] {
            *places = places.iter().map(moved).collect();
        }
        p.throwing_ops.extend(throws);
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
        for gone in &self.orders.gone {
            p.literal_orders.retain(|o| o != gone);
        }
        if !self.orders.come.is_empty() {
            p.literal_orders.extend(self.orders.come.iter().cloned());
            p.literal_orders.sort_unstable_by_key(place_and_order);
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
