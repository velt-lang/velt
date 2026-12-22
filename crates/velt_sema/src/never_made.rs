//! Interfaces the program never makes a value of (#379, sigx `patchProp.ts`: `key in dom` on an
//! `Element`, with `interface ShowElement extends HTMLElement { [ORIGINAL_DISPLAY]?: string }`
//! used only as `el as ShowElement`).
//!
//! `k in o` on an interface value refuses a name that another interface extending `o`'s
//! declares (`other_holder_declaring`, in_keys.rs): an object made as that interface and held as
//! `o`'s has the name, and only classes can be told apart at run time. A program that never
//! makes a value of that interface holds no such object, and the answer is exact without it.
//!
//! What makes a value of interface `X`: an object literal, spread or conversion whose type is
//! `X` (a `ToDyn` to `X` of a value that is not a class instance), a generic instantiated at `X`
//! (a call, `new` or method whose type arguments hold `X`: `T` may receive a literal or a
//! spread made into a `T`), the same for every interface extending `X`, and a cast to `X` of
//! anything but a value of `X`'s own parents, `X` itself, a class, `any` or `unknown` (an `as`
//! keeps the object it tests: made by whoever made it as the parent, which that type's own
//! answer covers; a conversion from `any` accepts only class instances, #4850). A class
//! implementing `X` makes none: its instances are told apart at run time (`held_declaring`).
//!
//! How the check finds out:
//!
//! - **Candidates**, found by one walk of the program's ASTs on first need (a program with no
//!   `in` meeting such an interface pays nothing): the names whose every mention as a type is
//!   the whole target of an `as` (`e as X`), a parent in another interface's `extends` or in a
//!   class's `implements`. Any other mention disqualifies the name, a parameter or field type
//!   included: a parameter of
//!   type `X` takes a literal at a call site, and following those is left for later, so this
//!   stays conservative. So does a type argument, an alias, a renaming import or export, and a
//!   name the program gives two interfaces (the walk goes by name).
//! - **Assumptions**: an `in` that leaves a candidate out records it ([`NeverMade::assumed`]).
//! - **Makers**: each cast to a program interface records whether it makes one
//!   ([`NeverMade::cast_made`], `member_cast.rs`); at the end of a round that took an assumption,
//!   the program's bodies are scanned for the other makers above ([`grown`]).
//! - **The second round**: when an assumed interface, or one extending it, was made, the program
//!   is checked again with it marked made (`lazy_std::Assumed::made_ifaces`, `crate::rounds`).
//!   Assumptions only go from "never made" to "made", so a program needs at most one more round
//!   per interface; after [`MAX_ROUNDS`] every interface counts as made. A round that took no
//!   assumption runs no scan and no round.
//!
//! The candidates and the makers are found over every module of the program, so a check by
//! units, which checks the app's modules against std's unit, gives the whole-program answer.

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast;
use velt_syntax::visit::{self, Visit};

use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, TyId, TyKind};

/// Rounds at most that mark interfaces made; after them every interface counts as made.
pub(crate) const MAX_ROUNDS: usize = 2;

/// This round's state (module docs).
#[derive(Clone, Default)]
pub(crate) struct NeverMade {
    /// The names whose every mention as a type is a cast target or a parent in `extends`,
    /// found on first need.
    pub(crate) candidates: Option<FxHashSet<String>>,
    /// The keys ([`key`]) of the interfaces the rounds before found made.
    pub(crate) made: FxHashSet<String>,
    /// The rounds gave up: every interface counts as made.
    pub(crate) off: bool,
    /// The interfaces an `in` of this round took as never made.
    pub(crate) assumed: Vec<DefId>,
    /// The interfaces a cast of this round made a value of.
    pub(crate) cast_made: Vec<DefId>,
    /// The answers of this round ([`Ctx::never_made`]).
    pub(crate) answers: Vec<(DefId, bool)>,
    /// Set by the type assertion of the cast being checked: whether it keeps its operand's
    /// object (`member_cast.rs`).
    pub(crate) operand_keeps: Option<bool>,
}

/// The key of interface `d` that stays the same from round to round: its module and name.
fn key(cx: &Ctx, d: DefId) -> Option<String> {
    let x = cx.iface(d)?;
    Some(format!("{}::{}", cx.modules[x.module].path, x.name))
}

/// The program's interfaces (not std's).
fn program_ifaces(cx: &Ctx) -> Vec<DefId> {
    (0..cx.info.len() as u32)
        .map(DefId)
        .filter(|&d| cx.iface(d).is_some_and(|x| !cx.scopes[x.module].is_std))
        .collect()
}

impl Ctx<'_> {
    /// Is `d` an interface of the program no value of which is made, as far as this round
    /// assumes (module docs): it and every program interface extending it are candidates, not
    /// found made by an earlier round. Recorded as an assumption when true.
    pub(crate) fn never_made(&mut self, d: DefId) -> bool {
        if self.objects.never_made.off || self.units_stage == crate::units::Stage::Std {
            return false;
        }
        let answer = match (self.objects.never_made.answers.iter()).find(|(x, _)| *x == d) {
            Some(&(_, v)) => v,
            None => {
                let v = self.never_made_now(d);
                self.objects.never_made.answers.push((d, v));
                v
            }
        };
        if answer && !self.objects.never_made.assumed.contains(&d) {
            self.objects.never_made.assumed.push(d);
        }
        answer
    }

    fn never_made_now(&mut self, d: DefId) -> bool {
        match self.iface(d) {
            Some(x) if !self.scopes[x.module].is_std && x.generics.names.is_empty() => {}
            _ => return false,
        }
        if self.objects.never_made.candidates.is_none() {
            let found = candidates(self);
            self.objects.never_made.candidates = Some(found);
        }
        let relatives: Vec<DefId> = (program_ifaces(self).into_iter())
            .filter(|&e| e == d || self.iface_extends_def(e, d, 0))
            .collect();
        relatives.into_iter().all(|e| {
            let name = self.iface(e).map(|x| x.name.clone()).unwrap_or_default();
            let candidate =
                (self.objects.never_made.candidates.as_ref()).is_some_and(|c| c.contains(&name));
            candidate && key(self, e).is_some_and(|k| !self.objects.never_made.made.contains(&k))
        })
    }

    /// A cast of this round to the program's interface type `target` made a value of it (module
    /// docs): recorded for [`grown`].
    pub(crate) fn note_cast_maker(&mut self, target: TyId) {
        let t = self.ty.opt_payload(target).unwrap_or(target);
        if let TyKind::Dyn(d, _) = *self.ty.kind(t) {
            let program = self.iface(d).is_some_and(|x| !self.scopes[x.module].is_std);
            if program && !self.objects.never_made.cast_made.contains(&d) {
                self.objects.never_made.cast_made.push(d);
            }
        }
    }

    /// Is `t` a type a cast to the program's interface `target` keeps the object of (module
    /// docs): `any`, `unknown`, the interface itself or one it extends, or a union or option of
    /// those? Anything else makes a value.
    pub(crate) fn cast_keeps_object(&mut self, t: TyId, target: TyId) -> bool {
        let target = self.ty.opt_payload(target).unwrap_or(target);
        let TyKind::Dyn(x, _) = *self.ty.kind(target) else {
            return true;
        };
        let t = self.ty.opt_payload(t).unwrap_or(t);
        if self.dynamic(t).is_some() || self.ty.is_bottom(t) {
            return true;
        }
        let members = self.union_members(t).unwrap_or_else(|| vec![t]);
        // A class instance is told apart at run time (`held_declaring`).
        members.into_iter().all(|m| {
            let m = self.ty.opt_payload(m).unwrap_or(m);
            self.class_of(m).is_some()
                || matches!(*self.ty.kind(m), TyKind::Dyn(p, _) if p == x || self.iface_extends_def(x, p, 0))
        })
    }
}

/// The names whose every mention as a type in the program's modules is the target of an `as`
/// or a parent in an interface's `extends` (module docs).
fn candidates(cx: &Ctx) -> FxHashSet<String> {
    let mut w = Mentions::default();
    for m in cx.modules.iter().filter(|m| !m.is_std) {
        visit::walk_module(&m.ast, &mut w);
    }
    let Mentions {
        declared, other, ..
    } = w;
    declared
        .into_iter()
        .filter(|n| !other.contains(n))
        .collect()
}

/// The walk of [`candidates`].
#[derive(Default)]
struct Mentions {
    /// The spans of the types that are a whole cast target or a parent in `extends`.
    allowed: FxHashSet<Span>,
    /// The names of the interfaces declared.
    declared: FxHashSet<String>,
    /// The names mentioned elsewhere.
    other: FxHashSet<String>,
}

/// The name a written type names, when it is a plain name (`X`, `ns.X`) without arguments.
fn plain_name(t: &ast::TypeExpr) -> Option<&str> {
    match &t.kind {
        ast::TypeExprKind::Named { path, args } if args.is_empty() => {
            path.last().map(|i| i.name.as_str())
        }
        _ => None,
    }
}

impl<'a> Visit<'a> for Mentions {
    fn item(&mut self, item: &'a ast::Item) {
        match &item.kind {
            ast::ItemKind::Interface(i) => {
                // Two interfaces of one name: the walk can't tell their mentions apart.
                if !self.declared.insert(i.name.name.clone()) {
                    self.other.insert(i.name.name.clone());
                }
                let parents = i.extends.iter().filter(|e| plain_name(e).is_some());
                self.allowed.extend(parents.map(|e| e.span));
            }
            // A class's instances are told apart at run time (`held_declaring`).
            ast::ItemKind::Class(c) => {
                let parents = c.implements.iter().filter(|e| plain_name(e).is_some());
                self.allowed.extend(parents.map(|e| e.span));
            }
            // `import { X as Y }`: `Y`'s mentions are `X`'s, which the walk doesn't follow.
            ast::ItemKind::Import(imp) => {
                let renamed = imp.names.iter().filter(|n| n.alias.is_some());
                self.other.extend(renamed.map(|n| n.name.name.clone()));
            }
            _ => {}
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        if let ast::ExprKind::Cast { ty, .. } = &e.kind {
            if plain_name(ty).is_some() {
                self.allowed.insert(ty.span);
            }
        }
    }

    fn ty(&mut self, t: &'a ast::TypeExpr) {
        let ast::TypeExprKind::Named { path, .. } = &t.kind else {
            return;
        };
        let Some(name) = path.last().map(|i| i.name.clone()) else {
            return;
        };
        if !(self.allowed.contains(&t.span) && plain_name(t).is_some()) {
            self.other.insert(name);
        }
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    NeverMade {
        candidates, made, off, assumed, cast_made, answers, operand_keeps,
    }
}

/// Did this round make a value of an interface it assumed never made (module docs)? Then the
/// interface is marked made in `made` (the keys of `lazy_std::Assumed::made_ifaces`), and the
/// program is checked again; `rounds` counts those rounds, and after [`MAX_ROUNDS`] `off` makes
/// every interface count as made.
pub(crate) fn grown(
    cx: &mut Ctx,
    made: &mut Vec<String>,
    rounds: &mut usize,
    off: &mut bool,
) -> bool {
    let assumed = std::mem::take(&mut cx.objects.never_made.assumed);
    if assumed.is_empty() || *off {
        return false;
    }
    let mut makers = std::mem::take(&mut cx.objects.never_made.cast_made);
    makers.extend(body_makers(cx));
    let mut new = vec![];
    for &a in &assumed {
        let made_now = (makers.iter()).any(|&m| m == a || cx.iface_extends_def(m, a, 0));
        if let Some(k) = key(cx, a).filter(|k| made_now && !made.contains(k)) {
            new.push(k);
        }
    }
    if new.is_empty() {
        return false;
    }
    *rounds += 1;
    if *rounds >= MAX_ROUNDS {
        *off = true;
    }
    made.extend(new);
    made.sort();
    made.dedup();
    true
}

/// Start a round with the interfaces the rounds before found made.
pub(crate) fn assume(cx: &mut Ctx, made: &[String], off: bool) {
    let n = &mut cx.objects.never_made;
    n.made = made.iter().cloned().collect();
    n.off = off;
}

/// The program's interfaces the program's bodies make a value of other than by a cast (module
/// docs): a `ToDyn` of a value that is not a class instance, and a type argument holding one.
fn body_makers(cx: &Ctx) -> Vec<DefId> {
    let ifaces: FxHashSet<DefId> = program_ifaces(cx).into_iter().collect();
    let mut out: FxHashSet<DefId> = FxHashSet::default();
    let mut scan = |e: &Expr| match &e.kind {
        E::ToDyn { expr, .. } => {
            if let TyKind::Dyn(d, _) = *cx.ty.kind(e.ty) {
                if ifaces.contains(&d) && cx.class_of(expr.ty).is_none() {
                    out.insert(d);
                }
            }
        }
        E::New { type_args, .. } => {
            for &t in type_args {
                held_ifaces(cx, t, &ifaces, &mut out, 0);
            }
        }
        // A call's type arguments, and an interface inside its result: std's calls lowered
        // without type arguments (`Array.from`) give theirs there. Not the result itself: a
        // cast's run-time test is a call giving the interface value it tested.
        E::Call { callee, .. } => {
            let args = match callee {
                Callee::Def(_, a) => &a[..],
                Callee::Dyn {
                    method_type_args, ..
                } => &method_type_args[..],
                _ => &[],
            };
            for &t in args {
                held_ifaces(cx, t, &ifaces, &mut out, 0);
            }
            let r = cx.ty.opt_payload(e.ty).unwrap_or(e.ty);
            match cx.ty.kind(r) {
                TyKind::Dyn(_, inner) => {
                    for &t in inner {
                        held_ifaces(cx, t, &ifaces, &mut out, 1);
                    }
                }
                _ => held_ifaces(cx, r, &ifaces, &mut out, 0),
            }
        }
        _ => {}
    };
    for (i, def) in cx.defs.iter().enumerate() {
        let std = (cx.try_fn(DefId(i as u32))).is_some_and(|f| cx.scopes[f.module].is_std);
        match def {
            Some(Def::Fn(f)) if !std => crate::visit_ref::exprs(&f.body.block, &mut scan),
            Some(Def::Global(g)) => crate::visit_ref::exprs_in(&g.init, &mut scan),
            _ => {}
        }
    }
    out.into_iter().collect()
}

/// Add the interfaces of `ifaces` that type `t` holds (in a union, an array, a type argument, a
/// function's parameters or result, …) to `out`.
fn held_ifaces(
    cx: &Ctx,
    t: TyId,
    ifaces: &FxHashSet<DefId>,
    out: &mut FxHashSet<DefId>,
    depth: u32,
) {
    if depth > 16 {
        return;
    }
    let inner: Vec<TyId> = match cx.ty.kind(t).clone() {
        TyKind::Dyn(i, args) => {
            if ifaces.contains(&i) {
                out.insert(i);
            }
            args
        }
        TyKind::Adt(_, args) | TyKind::Tuple(args) | TyKind::Op(_, args) => args,
        TyKind::Array(x) | TyKind::Shared(x) | TyKind::Ptr(x) | TyKind::Option(x, _) => vec![x],
        TyKind::Map(k, v) | TyKind::Result(k, v) | TyKind::Promise(k, v) => vec![k, v],
        TyKind::FnPtr { params, ret, .. } => params.into_iter().chain([ret]).collect(),
        _ => vec![],
    };
    for x in inner {
        held_ifaces(cx, x, ifaces, out, depth + 1);
    }
}
