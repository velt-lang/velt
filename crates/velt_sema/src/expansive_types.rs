//! Generic types that refer to themselves at a growing type argument
//! (`type L<T> = { v: T; n: L<T[]> | null }`). TypeScript accepts them, but Velt lays out,
//! drops, compares and generates code for each instantiation of a type separately, and
//! `L<number>` needs `L<number[]>`, which needs `L<number[][]>`, without end: lowering never
//! finished (its stack overflowed), whether the program only held such a value or gave it to
//! `JSON.parse`, `JSON.stringify` or `deepEqual`.
//!
//! The check is the expansion test of [`crate::instantiation_cycles`] applied to type
//! definitions: a node per type parameter of a generic type, and for each type `G<…>` a member of
//! a definition `D` mentions (a field, a union member or enum payload, the base class), an edge
//! from every parameter of `D` to the parameter of `G` whose argument mentions it. The edge grows
//! when that argument is more than the bare parameter. A definition with a growing edge inside a
//! strongly connected component is *expansive*: every instantiation of it has infinitely many
//! types, and so has every type whose members reach one.
//!
//! Each function that mentions such a type (in an expression's type, a call's type arguments or
//! its signature) gets one error, at a call that instantiates a generic function with it when it
//! has one (`JSON.parse<L<number>>(…)`), else at its first mention. A program without generic
//! types that grow is not visited further.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnKind};
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Mentions, Program, TyId, TyKind, TyTable,
};
use crate::instantiation_cycles::Graph;
use crate::types::children;

/// An expansive definition: its type with its own parameters (`L<T>`) and the growing mention
/// that makes it so (`L<T[]>`), as messages show them.
struct Expansive {
    own: String,
    grown: String,
}

/// Reports every function that mentions a type of an expansive definition (`true`: something
/// was reported; the passes that follow must not run then).
pub(crate) fn check(cx: &mut Ctx) -> bool {
    let members = type_members(cx, false);
    check_with(cx, members)
}

/// [`check`] once the program's bodies are checked, before any pass walks the types they reach:
/// a walk that asks no `Ctx::grows_without_end` would not come to an end. Of the program's own
/// types, as std has no such type: what a program without one pays is a look at those.
pub(crate) fn check_early(cx: &mut Ctx) {
    let members = type_members(cx, true);
    cx.objects.endless = check_with(cx, members);
}

fn check_with(cx: &mut Ctx, members: Vec<(DefId, Vec<TyId>)>) -> bool {
    let expansive = expansive_defs(cx, &members);
    if expansive.is_empty() {
        return false;
    }
    let bad = expansive.keys().map(|d| (*d, *d)).collect();
    let bad = reaching(&cx.ty.table, &members, bad);
    // The methods of an expansive type itself (and the closures in them) run only on its
    // values, which are reported where they are made. A static method runs without one, and may
    // be where one is made.
    let own_methods: FxHashSet<String> = (cx.info.iter())
        .filter_map(|i| match i {
            DefInfo::Fn(f)
                if f.kind != FnKind::Static && f.owner.is_some_and(|o| bad.contains_key(&o)) =>
            {
                Some(f.name.clone())
            }
            _ => None,
        })
        .collect();
    let mut reported = false;
    for i in 0..cx.defs.len() {
        let d = DefId(i as u32);
        match &cx.info[i] {
            DefInfo::Fn(f) => {
                let enclosing = f.name.split("::{closure").next().unwrap_or(&f.name);
                if own_methods.contains(enclosing) {
                    continue;
                }
            }
            // A module constant or variable of such a type.
            DefInfo::Global(g) => {
                let (ty, span) = (g.ty, g.span);
                if reaches(&cx.ty.table, ty, &bad).is_some() {
                    let shown = cx.display(ty);
                    report(cx, &expansive, &bad, span, (ty, shown), None);
                    reported = true;
                }
                continue;
            }
            _ => continue,
        }
        if let Some((span, ty, call)) = first_mention(cx, d, &bad) {
            // A generic function's own type parameters, by their names.
            let names = match &cx.info[i] {
                DefInfo::Fn(f) => f.generics.names.clone(),
                _ => vec![],
            };
            let shown = cx.display_in(ty, &names);
            report(cx, &expansive, &bad, span, (ty, shown), call);
            reported = true;
        }
    }
    // A walk stopped at one (`ObjectState::expansive_cut`) and nothing above mentions it: the
    // definition itself, so the walk's answer is never used.
    if let Some(d) = cx.objects.expansive_cut.filter(|_| !reported) {
        let span = match &cx.info[d.0 as usize] {
            DefInfo::Adt(a) => a.span,
            DefInfo::Enum(e) => e.span,
            DefInfo::Iface(f) => f.span,
            _ => return reported,
        };
        let shown = expansive.get(&d).map(|e| e.own.clone()).unwrap_or_default();
        report_at(cx, &expansive, d, span, shown, None);
        reported = true;
    }
    reported
}

/// The member types of every struct, class, object type, union and enum (with its own type
/// parameters as `Param`).
///
/// In the app's stage of a check by units, the app's alone: std's check found no expansive
/// definition in std, and no std type mentions one of the app's, so no cycle of the graph passes
/// through std's (reading them would decode every one of std's unit). `own`: the program's alone
/// in any check (and the unions, which name no module).
fn type_members(cx: &Ctx, own: bool) -> Vec<(DefId, Vec<TyId>)> {
    let mut out = vec![];
    let from = match cx.units_stage {
        crate::units::Stage::App => cx.unit_base as usize,
        _ => 0,
    };
    for i in from..cx.info.len() {
        let info = &cx.info[i];
        let module = match info {
            DefInfo::Adt(a) => Some(a.module),
            DefInfo::Iface(f) => Some(f.module),
            _ => None,
        };
        if own && module.is_some_and(|m| cx.scopes[m].is_std) {
            continue;
        }
        let tys: Vec<TyId> = match info {
            DefInfo::Adt(a) => (a.fields.iter().map(|f| f.ty)).chain(a.base).collect(),
            DefInfo::Enum(e) => (e.variants.iter())
                .flat_map(|v| v.payload.iter().copied())
                .collect(),
            DefInfo::Iface(f) => f.fields.iter().map(|f| f.ty).collect(),
            _ => continue,
        };
        out.push((DefId(i as u32), tys));
    }
    out
}

fn generic_names<'a>(cx: &'a Ctx, d: DefId) -> &'a [String] {
    match &cx.info[d.0 as usize] {
        DefInfo::Adt(a) => &a.generics.names,
        DefInfo::Enum(e) => &e.generics.names,
        DefInfo::Iface(f) => &f.generics.names,
        _ => &[],
    }
}

/// Every type `G<args>` (an object type, union or interface) in `t`, outermost first.
fn named_in(ty: &TyTable, t: TyId, f: &mut impl FnMut(DefId, &[TyId], TyId)) {
    #[cfg(test)]
    tests::LOOKS.with(|n| n.set(n.get() + 1));
    let (mut met, mut todo) = (FxHashSet::default(), vec![t]);
    while let Some(t) = todo.pop() {
        if !met.insert(t) {
            continue;
        }
        let k = ty.kind(t);
        if let TyKind::Adt(g, args) | TyKind::Dyn(g, args) = k {
            f(*g, args, t);
        }
        todo.extend(children(k).into_iter().rev());
    }
}

/// The type parameters `t` mentions.
fn params_in(ty: &TyTable, t: TyId) -> Vec<u32> {
    let (mut out, mut met, mut todo) = (vec![], FxHashSet::default(), vec![t]);
    while let Some(t) = todo.pop() {
        if ty.may_mention(t, Mentions::PARAM) && met.insert(t) {
            match ty.kind(t) {
                TyKind::Param(p) => out.push(*p),
                k => todo.extend(children(k)),
            }
        }
    }
    out
}

/// The definitions of `p`, a program that was checked, whose types reach one that never ends. No
/// code of it mentions such a type, or [`check`] had refused it: only the declarations do, and
/// what sema interned for them. A walk over all types of the table has to leave these out.
pub fn unused_endless(p: &Program) -> FxHashSet<DefId> {
    // Only a type with a type parameter grows (`cycle_defs`): few of all the program's.
    let grows = |t: TyId| p.types.may_mention(t, Mentions::PARAM);
    let ends: FxHashMap<DefId, DefId> = (cycle_defs(&p.types, &members_of(p, grows)).into_iter())
        .map(|(d, _)| (d, d))
        .collect();
    if ends.is_empty() {
        return FxHashSet::default();
    }
    let all = members_of(p, |_| true);
    reaching(&p.types, &all, ends).into_keys().collect()
}

/// The member types of `p`'s definitions that `of` takes, of those that have one.
fn members_of(p: &Program, of: impl Fn(TyId) -> bool) -> Vec<(DefId, Vec<TyId>)> {
    let mut out = vec![];
    for (i, d) in p.defs.iter().enumerate() {
        let tys: Vec<TyId> = match d {
            Def::Adt(a) => (a.fields.iter().map(|f| f.ty))
                .chain(a.base)
                .filter(|&t| of(t))
                .collect(),
            Def::Enum(e) => (e.variants.iter())
                .flat_map(|v| v.payload.iter().copied())
                .filter(|&t| of(t))
                .collect(),
            Def::Interface(i) => i.fields.iter().map(|f| f.ty).filter(|&t| of(t)).collect(),
            _ => continue,
        };
        if !tys.is_empty() {
            out.push((DefId(i as u32), tys));
        }
    }
    out
}

/// Does `t` mention one of `defs`?
pub fn mentions_one(ty: &TyTable, t: TyId, defs: &FxHashSet<DefId>) -> bool {
    let mut found = false;
    named_in(ty, t, &mut |g, _, _| found |= defs.contains(&g));
    found
}

/// `bad` and the definitions whose types reach one of it, each with the one it reaches: a walk
/// back over what mentions each, so a long chain of types is walked once.
fn reaching(
    ty: &TyTable,
    members: &[(DefId, Vec<TyId>)],
    mut bad: FxHashMap<DefId, DefId>,
) -> FxHashMap<DefId, DefId> {
    let mut mentioned_by: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
    for (d, tys) in members {
        for t in tys {
            named_in(ty, *t, &mut |g, _, _| {
                let by = mentioned_by.entry(g).or_default();
                if by.last() != Some(d) {
                    by.push(*d);
                }
            });
        }
    }
    // The nearest one, and of several as near the first: what an error names must not vary.
    let mut found: Vec<DefId> = bad.keys().copied().collect();
    found.sort();
    let mut next = 0;
    while let Some(g) = found.get(next).copied() {
        next += 1;
        let root = bad[&g];
        for d in mentioned_by.get(&g).into_iter().flatten() {
            if !bad.contains_key(d) {
                bad.insert(*d, root);
                found.push(*d);
            }
        }
    }
    bad
}

/// An edge from a type parameter of a definition to one of a type its members mention:
/// `(from, to, grows, the mention)`.
type TypeEdge = ((DefId, u32), (DefId, u32), bool, TyId);

/// Is `d` an expansive definition (module docs)? For the walks that substitute field types and
/// run before [`check`] (`Ctx::holds_lock` and the others in known.rs): they stop at such a type,
/// whose fields never end, and [`check`] reports every function that mentions it.
pub(crate) fn is_expansive(cx: &Ctx, d: DefId) -> bool {
    let members = type_members(cx, false);
    cycle_defs(&cx.ty.table, &members).iter().any(|x| x.0 == d)
}

impl Ctx<'_> {
    /// Does a walk that substitutes field types stop at `d<args>`, whose fields never end? Then
    /// [`check`] reports the definition (`ObjectState::expansive_cut`), so what the walk takes
    /// `d<args>` for is never used.
    pub(crate) fn cut_growing(&mut self, d: DefId, args: &[TyId]) -> bool {
        let cut = self.grows_without_end(d, args);
        if cut {
            self.objects.expansive_cut = Some(d);
        }
        cut
    }

    /// Is `d<args>` a type a walk that substitutes field types got to by going round an expansive
    /// definition: are its arguments nested deeper than any program's?
    pub(crate) fn grows_without_end(&self, d: DefId, args: &[TyId]) -> bool {
        self.args_too_deep(args) && is_expansive(self, d)
    }

    /// Is `d` an object type or a union, a definition of its own at each step of a type that grows
    /// by one?
    pub(crate) fn expansive_member(&self, d: DefId) -> bool {
        match &self.info[d.0 as usize] {
            DefInfo::Adt(a) => a.kind == crate::hir::AdtKind::Anon,
            DefInfo::Enum(e) => e.is_union,
            _ => false,
        }
    }

    /// [`Types::args_too_deep`](crate::types::Types::args_too_deep), with the fields of object
    /// types and the members of unions, which are definitions of their own: `N<{ x: X }>` in
    /// `N<X>` grows by one at each step, each without arguments. A type met before is no level: a
    /// recursive one ends.
    fn args_too_deep(&self, args: &[TyId]) -> bool {
        let mut seen: FxHashSet<TyId> = args.iter().copied().collect();
        let mut level = args.to_vec();
        for _ in 0..crate::types::MAX_ARG_DEPTH {
            let mut next = vec![];
            for t in level {
                let k = self.ty.kind(t);
                next.extend(crate::types::children(k));
                if let TyKind::Adt(d, _) = k {
                    match &self.info[d.0 as usize] {
                        DefInfo::Adt(a) if a.kind == crate::hir::AdtKind::Anon => {
                            next.extend(a.fields.iter().map(|f| f.ty));
                        }
                        DefInfo::Enum(e) if e.is_union => {
                            next.extend(e.variants.iter().flat_map(|v| v.payload.iter().copied()));
                        }
                        _ => {}
                    }
                }
            }
            next.retain(|t| seen.insert(*t));
            if next.is_empty() {
                return false;
            }
            level = next;
        }
        true
    }
}

/// `t` as a message shows it: an object type moved out of a recursive alias
/// (`recursive_aliases::members`) as that alias at its arguments, `G<T[]>`.
fn shown(cx: &Ctx, t: TyId, names: &[String]) -> String {
    let member = match cx.ty.kind(t) {
        TyKind::Adt(d, args) => cx.adt(*d).map(|a| (&a.name, args)),
        _ => None,
    };
    match member.and_then(|(n, args)| Some((crate::recursive_aliases::member_of(n)?, args))) {
        Some((alias, args)) => {
            let args: Vec<String> = args.iter().map(|a| cx.display_in(*a, names)).collect();
            format!("{alias}<{}>", args.join(", "))
        }
        None => cx.display_in(t, names),
    }
}

/// The definitions with a parameter in a strongly connected component of the expansion graph
/// that has a growing edge, each with a mention of its own in that component.
fn cycle_defs(ty: &TyTable, members: &[(DefId, Vec<TyId>)]) -> Vec<(DefId, TyId)> {
    let mut edges: Vec<TypeEdge> = vec![];
    for (d, tys) in members {
        for t in tys {
            if !ty.may_mention(*t, Mentions::PARAM) {
                continue;
            }
            named_in(ty, *t, &mut |g, args, at| {
                for (j, a) in args.iter().enumerate() {
                    for p in params_in(ty, *a) {
                        let bare = matches!(ty.kind(*a), TyKind::Param(q) if *q == p);
                        edges.push(((*d, p), (g, j as u32), !bare, at));
                    }
                }
            });
        }
    }
    if !edges.iter().any(|e| e.2) {
        return vec![];
    }
    let pairs: Vec<_> = edges.iter().map(|e| (e.0, e.1)).collect();
    let graph = Graph::of(&pairs);
    let comp = graph.components();
    let growing: FxHashSet<usize> = (edges.iter())
        .filter(|(from, to, grows, _)| *grows && comp[graph.index[from]] == comp[graph.index[to]])
        .map(|(from, _, _, _)| comp[graph.index[from]])
        .collect();
    let mut defs: Vec<(DefId, TyId)> = vec![];
    for (from, to, _, at) in &edges {
        let c = comp[graph.index[from]];
        if growing.contains(&c) && comp[graph.index[to]] == c && !defs.iter().any(|x| x.0 == from.0)
        {
            defs.push((from.0, *at));
        }
    }
    defs
}

/// The expansive definitions, with what makes each so.
fn expansive_defs(cx: &mut Ctx, members: &[(DefId, Vec<TyId>)]) -> FxHashMap<DefId, Expansive> {
    let mut out = FxHashMap::default();
    let defs = cycle_defs(&cx.ty.table, members);
    let in_cycle: FxHashSet<DefId> = defs.iter().map(|x| x.0).collect();
    for (d, at) in defs {
        let names = generic_names(cx, d).to_vec();
        let params: Vec<TyId> = (0..names.len() as u32).map(|p| cx.ty.param(p)).collect();
        let own_ty = match &cx.info[d.0 as usize] {
            DefInfo::Iface(_) => cx.ty.intern(TyKind::Dyn(d, params.clone())),
            _ => cx.ty.intern(TyKind::Adt(d, params.clone())),
        };
        // Where `d` meets itself again: in a member, or a member of a member in its cycle.
        let grown = self_mention(cx, members, &in_cycle, d, &params).unwrap_or(at);
        let own = shown(cx, own_ty, &names);
        let grown = shown(cx, grown, &names);
        out.insert(d, Expansive { own, grown });
    }
    out
}

/// The first type `d<args>` (other than `d`'s own parameters) that `d`'s members reach within
/// three steps through definitions of its cycle, substituted.
fn self_mention(
    cx: &mut Ctx,
    members: &[(DefId, Vec<TyId>)],
    in_cycle: &FxHashSet<DefId>,
    d: DefId,
    params: &[TyId],
) -> Option<TyId> {
    let of = |g: DefId| members.iter().find(|m| m.0 == g).map(|m| m.1.clone());
    let mut level: Vec<TyId> = of(d)?;
    for _ in 0..3 {
        let mut next = vec![];
        for t in level {
            let mut found = vec![];
            named_in(&cx.ty.table, t, &mut |g, args, at| {
                found.push((g, args.to_vec(), at))
            });
            for (g, args, at) in found {
                if g == d && args != params {
                    return Some(at);
                }
                if g != d && in_cycle.contains(&g) {
                    for m in of(g).unwrap_or_default() {
                        next.push(cx.subst(m, &args));
                    }
                }
            }
        }
        level = next;
    }
    None
}

/// The expansive definition `t` reaches through a definition of `bad`, if any.
fn reaches(ty: &TyTable, t: TyId, bad: &FxHashMap<DefId, DefId>) -> Option<DefId> {
    let mut found = None;
    named_in(ty, t, &mut |g, _, _| {
        if found.is_none() {
            found = bad.get(&g).copied();
        }
    });
    found
}

/// Where the function `d` first mentions a type that reaches an expansive definition: the span,
/// the type, and the generic function called with it when the mention is a call's type argument
/// (preferred over any other mention).
fn first_mention(
    cx: &mut Ctx,
    d: DefId,
    bad: &FxHashMap<DefId, DefId>,
) -> Option<(Span, TyId, Option<DefId>)> {
    let DefInfo::Fn(info) = &cx.info[d.0 as usize] else {
        return None;
    };
    let sig: Vec<(TyId, Span)> = (info.params.iter())
        .map(|p| (p.ty, p.span))
        .chain(std::iter::once((
            info.ret,
            info.ret_span.unwrap_or(info.span),
        )))
        .collect();
    let mut first: Option<(Span, TyId)> = None;
    let mut call: Option<(Span, TyId, DefId)> = None;
    if let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) {
        let tys = &cx.ty;
        let hit = |t: TyId| {
            let mut found = false;
            named_in_types(tys, t, &mut |g| found |= bad.contains_key(&g));
            found
        };
        crate::visit_ref::exprs(&f.body.block, &mut |e: &Expr| {
            if call.is_some() {
                return;
            }
            if let E::Call {
                callee: Callee::Def(g, targs),
                ..
            } = &e.kind
            {
                if let Some(t) = targs.iter().copied().find(|t| hit(*t)) {
                    call = Some((e.span, t, *g));
                    return;
                }
            }
            if first.is_none() && hit(e.ty) {
                first = Some((e.span, e.ty));
            }
        });
    }
    if let Some((span, t, g)) = call {
        return Some((span, t, Some(g)));
    }
    if let Some((span, t)) = first {
        return Some((span, t, None));
    }
    let (t, span) = sig
        .into_iter()
        .find(|(t, _)| reaches(&cx.ty.table, *t, bad).is_some())?;
    Some((span, t, None))
}

/// [`named_in`] over the type table alone (inside a visit of a body, which borrows the defs).
fn named_in_types(tys: &crate::types::Types, t: TyId, f: &mut impl FnMut(DefId)) {
    tys.visit(t, &mut |k| {
        if let TyKind::Adt(g, _) | TyKind::Dyn(g, _) = k {
            f(*g);
        }
    });
}

fn report(
    cx: &mut Ctx,
    expansive: &FxHashMap<DefId, Expansive>,
    bad: &FxHashMap<DefId, DefId>,
    span: Span,
    (ty, shown): (TyId, String),
    call: Option<DefId>,
) {
    if let Some(root) = reaches(&cx.ty.table, ty, bad) {
        report_at(cx, expansive, root, span, shown, call);
    }
}

/// The error for a mention of a type that reaches the expansive definition `root`.
fn report_at(
    cx: &mut Ctx,
    expansive: &FxHashMap<DefId, Expansive>,
    root: DefId,
    span: Span,
    shown: String,
    call: Option<DefId>,
) {
    let Some(e) = expansive.get(&root) else {
        return;
    };
    let what = match call.map(|g| callee_name(cx, g)) {
        Some(n) if n == "JSON.parse" => "so `JSON.parse` cannot read it".to_string(),
        Some(n) if n == "JSON.stringify" => "so `JSON.stringify` cannot write it".to_string(),
        Some(n) if COMPARERS.contains(&short(&n)) => {
            format!("so `{}` cannot compare it", short(&n))
        }
        Some(n) => format!("so `{n}` cannot be compiled for `{shown}`"),
        None => format!("so a value of `{shown}` cannot be compiled"),
    };
    cx.error(
        Diagnostic::error(
            format!(
                "`{}` refers to itself at a growing type argument (`{}`), {what}",
                e.own, e.grown
            ),
            span,
        )
        .with_note(format!(
            "Velt compiles each instantiation of a type separately, and each `{}` needs one with a longer type argument, without end (TypeScript accepts the type); give the member a type that does not grow, or a `JsonValue`",
            e.own
        )),
    );
}

/// The functions and methods (by their own name) that compare values by their contents.
const COMPARERS: &[&str] = &["deepEqual", "toEqual", "assertEq"];

/// A method's own name (`toEqual` of `Expect.toEqual`).
fn short(n: &str) -> &str {
    n.rsplit('.').next().unwrap_or(n)
}

/// A function's name as users write it: `JSON.parse` for a static method, `deepEqual` for a
/// function.
fn callee_name(cx: &Ctx, g: DefId) -> String {
    let name = match &cx.defs[g.0 as usize] {
        Some(Def::Fn(f)) => f.name.as_str(),
        _ => return "?".into(),
    };
    let name = name.split("::{closure").next().unwrap_or(name);
    let mut parts = name.rsplit("::");
    let last = parts.next().unwrap_or(name);
    match parts.next() {
        Some(owner) if owner.starts_with(|c: char| c.is_ascii_uppercase()) => {
            format!("{owner}.{last}")
        }
        _ => last.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::reaching;
    use crate::hir::{DefId, TyId, TyKind};
    use crate::types::{Types, MAX_ARG_DEPTH};

    /// Whether a type argument nests too deep is found by looking at each type once per level,
    /// not at every mention: here a type mentions the one before twice at each of 200 levels.
    #[test]
    fn depth_of_types_mentioned_twice() {
        let mut ty = Types::new();
        let mut levels = vec![ty.intern(TyKind::Bool)];
        for i in 0..200 {
            let t = levels[i];
            levels.push(ty.intern(TyKind::Tuple(vec![t, t])));
        }
        let limit = MAX_ARG_DEPTH as usize;
        for (depth, deep) in [(0, false), (limit - 1, false), (limit, true), (200, true)] {
            assert_eq!(ty.args_too_deep(&[levels[depth]]), deep, "{depth} levels");
        }
        assert!(!ty.args_too_deep(&[]));
    }

    thread_local! {
        /// How many types [`super::named_in`] looked through.
        pub(super) static LOOKS: Cell<u32> = const { Cell::new(0) };
    }

    /// A long chain of types that ends at an endless one is walked once, not once per type of it.
    #[test]
    fn a_chain_that_reaches_an_endless_type_is_walked_once() {
        const TYPES: u32 = 500;
        let mut ty = Types::new();
        let mut members: Vec<(DefId, Vec<TyId>)> = (0..TYPES)
            .map(|i| (DefId(i), vec![ty.intern(TyKind::Adt(DefId(i + 1), vec![]))]))
            .collect();
        members.push((DefId(TYPES + 1), vec![ty.intern(TyKind::Bool)]));
        let end = DefId(TYPES);
        LOOKS.with(|n| n.set(0));
        let bad = reaching(&ty.table, &members, [(end, end)].into_iter().collect());
        assert_eq!(bad.len() as u32, TYPES + 1);
        assert!(bad.values().all(|&root| root == end));
        // Each definition's one member, once.
        assert_eq!(LOOKS.with(Cell::get), TYPES + 1);
    }
}
