//! The program's methods that a call runs without naming them, for the checks of `with` callbacks:
//! - a value written as text runs its `toString`, as JSON its `toJSON`: by an intrinsic, by std's
//!   generated writer, or in a generic function given the value (`xs.join()`, a helper around
//!   `JSON.stringify`);
//! - a member read, written or called through an `any` runs a getter, a setter or a method.
//!
//! An `any` holds an object of a class only where the program makes one of it ([`Made`]).
//!
//! What `` `${x}` `` runs of an `x` whose class is known is a call by name already
//! (`body/expr`), and a member read by a key that is not written out is not followed.

use std::cell::{OnceCell, RefCell};

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::summary::{bit, Summaries};
use crate::body::expr::iface_adapt::has_params;
use crate::body::lazy_std;
use crate::ctx::Ctx;
use crate::defs::{is_setter_key, DefInfo};
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic as I, Lit, TyId, TyKind};
use crate::replaced_holders::implicit::Implicit;
use crate::units::kind;

/// Written as text, and as JSON: bits of [`Hidden::writes`].
const TEXT: u8 = 1;
const JSON: u8 = 2;

/// The methods a value written as text may run through an `any`.
const TO_TEXT: [&str; 3] = ["toString", "valueOf", "[Symbol.toPrimitive]"];
const TO_JSON: &str = "toJSON";

/// What the hidden calls are found by, each part when it is first asked for.
#[derive(Default)]
pub(crate) struct Hidden {
    /// The program's methods and accessors, by name.
    methods: OnceCell<FxHashMap<String, Vec<DefId>>>,
    implicit: OnceCell<Implicit>,
    /// The getters that implementations have for an interface's.
    getters: OnceCell<FxHashSet<DefId>>,
    /// The classes whose objects an `any` of the program may hold.
    held: OnceCell<FxHashSet<DefId>>,
    /// How each generic function writes a value whose type its type arguments give.
    writes: RefCell<FxHashMap<DefId, u8>>,
}

/// How code uses the members of an `any` without naming them ([`Hidden::unnamed`]).
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct Unnamed {
    pub reads: bool,
    pub writes: bool,
    pub calls: bool,
}

impl Unnamed {
    /// Notes the call of `i` with `args`: is a member of an `any` named by a key not written out?
    pub(crate) fn note(&mut self, i: I, args: &[Expr]) {
        let named = args.get(1).is_some_and(|k| written(k).is_some());
        match i {
            I::AnyGet | I::AnyIndex if !named => self.reads = true,
            I::AnySet | I::AnySetIndex if !named => self.writes = true,
            I::AnyCall if !named => (self.reads, self.calls) = (true, true),
            _ => {}
        }
    }
}

impl Hidden {
    fn named<'a>(&'a self, cx: &Ctx, name: &str) -> &'a [DefId] {
        let methods = self.methods.get_or_init(|| {
            let mut out: FxHashMap<String, Vec<DefId>> = FxHashMap::default();
            for d in own_fns(cx) {
                let f = cx.fn_info(d);
                if f.this.is_none() || cx.scopes[f.module].is_std {
                    continue;
                }
                if let Some((_, m)) = f.name.split_once('.') {
                    out.entry(m.to_string()).or_default().push(d);
                }
            }
            out
        });
        methods.get(name).map_or(&[], |v| v.as_slice())
    }

    /// The methods the call of `callee` with `args` may run on an argument, each with the index
    /// of that argument.
    pub(super) fn targets(&self, cx: &Ctx, callee: &Callee, args: &[Expr]) -> Vec<(DefId, usize)> {
        let how = match callee {
            Callee::Intrinsic(i) => match i {
                I::AnyGet | I::AnyCall | I::AnySet => {
                    let mut out = self.member(cx, *i, args);
                    out.retain(|t| self.in_any(cx, t.0));
                    return out;
                }
                I::ToString | I::TemplateToString | I::ConcatToString | I::ErrorText => TEXT,
                _ => return vec![],
            },
            Callee::Def(g, targs) if !targs.is_empty() => self.writes(cx, *g),
            _ => return vec![],
        };
        if how == 0 {
            return vec![];
        }
        let mut names: Vec<&str> = vec![];
        if how & TEXT != 0 {
            names.extend(TO_TEXT);
        }
        if how & JSON != 0 {
            names.push(TO_JSON);
        }
        names.retain(|n| !self.named(cx, n).is_empty());
        if names.is_empty() {
            return vec![];
        }
        let mut out = vec![];
        for (i, a) in args.iter().enumerate() {
            let of = given(a);
            if cx.dynamic(of.ty).is_some() {
                let all = names.iter().flat_map(|n| self.named(cx, n));
                out.extend(all.filter(|&&d| self.in_any(cx, d)).map(|&d| (d, i)));
                continue;
            }
            // The call of the generic function knows the type (`writes`).
            if has_params(cx, of.ty) {
                continue;
            }
            // What a weak map drops is not written.
            let im = (self.implicit).get_or_init(|| Implicit::new(cx, vec![]));
            let hooks = im.hooks_reached(cx, of.ty);
            let run = |d: &DefId| names.iter().any(|n| self.named(cx, n).contains(d));
            out.extend(hooks.into_iter().filter(run).map(|d| (d, i)));
        }
        out.sort_by_key(|t| (t.0 .0, t.1));
        out.dedup();
        out
    }

    /// The accessors and methods that the read, write or call `i` of a member of an `any` with
    /// `args` may run.
    pub(crate) fn members(&self, cx: &Ctx, i: I, args: &[Expr]) -> Vec<DefId> {
        match i {
            I::AnyGet | I::AnyCall | I::AnySet => {
                self.member(cx, i, args).into_iter().map(|t| t.0).collect()
            }
            _ => vec![],
        }
    }

    /// What code that has an `any` or an `unknown` may run of an object it holds, by names that
    /// nothing in the code says: what makes a number or a text of it ([`TO_TEXT`]), and where a
    /// member is read, written or called by a key known only at run time, or the `any` is given to
    /// std, which may list what it holds (`{ ...x }`, `JSON.stringify(x)`), its accessors and methods.
    pub(crate) fn unnamed(&self, cx: &Ctx, by: Unnamed) -> Vec<DefId> {
        let mut out: Vec<DefId> = (TO_TEXT.iter())
            .flat_map(|n| self.named(cx, n))
            .copied()
            .collect();
        if by.reads || by.writes || by.calls {
            let methods = self.methods.get().into_iter().flatten();
            for (name, of) in methods {
                let setter = is_setter_key(name);
                let runs = |d: &&DefId| match (setter, self.is_getter(cx, **d)) {
                    (true, _) => by.writes,
                    (_, true) => by.reads,
                    _ => by.calls,
                };
                out.extend(of.iter().filter(runs));
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Is method `d` a getter: of a class, or of an object literal, by the interface it is made as?
    fn is_getter(&self, cx: &Ctx, d: DefId) -> bool {
        let of_literals = self.getters.get_or_init(|| {
            let mut out = FxHashSet::default();
            for i in cx.impls.iter().filter(|i| cx.has_impl(i)) {
                let slots = cx.iface(i.iface).into_iter().flat_map(|x| &x.methods);
                let of = i.methods.iter().zip(slots).filter(|(_, m)| m.is_getter);
                out.extend(of.map(|(&d, _)| d));
            }
            out
        });
        cx.fn_info(d).is_getter || of_literals.contains(&d)
    }

    /// The accessors and methods `x.key`, `x.key = v` or `x.key(…)` of an `any` may run.
    fn member(&self, cx: &Ctx, i: I, args: &[Expr]) -> Vec<(DefId, usize)> {
        let [x, key, ..] = args else {
            return vec![];
        };
        let Some(name) = written(key) else {
            return vec![];
        };
        let setter = format!("set {name}");
        let name = if i == I::AnySet { &setter } else { name };
        let class = class_of(cx, x);
        (self.named(cx, name).iter())
            .filter(|&&d| {
                let owner = cx.fn_info(d).owner;
                class.is_none_or(|c| {
                    owner.is_none_or(|o| cx.class_extends(c, o) || cx.class_extends(o, c))
                })
            })
            .map(|&d| (d, 0))
            .collect()
    }

    /// May an `any` hold an object that has method `m`?
    fn in_any(&self, cx: &Ctx, m: DefId) -> bool {
        let held = self.held.get_or_init(|| {
            let mut made = Made::default();
            let mut each = |e: &Expr| made.note(cx, e);
            for d in own_fns(cx) {
                if cx.scopes[cx.fn_info(d).module].is_std {
                    continue;
                }
                if let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) {
                    crate::visit_ref::exprs(&f.body.block, &mut each);
                }
            }
            // Std's too, those of the modules the program has.
            let with_inits = [kind::GLOBAL, kind::ADT].map(|k| lazy_std::defs_of(cx, k));
            for i in with_inits.into_iter().flatten() {
                let inits = match &cx.info[i] {
                    DefInfo::Global(g) => g.init.as_ref().into_iter().collect::<Vec<_>>(),
                    DefInfo::Adt(a) => (a.fields.iter().filter_map(|f| f.default.as_ref()))
                        .chain(a.redefined.iter().filter_map(|r| r.init.as_ref()))
                        .collect(),
                    _ => continue,
                };
                for e in inits {
                    crate::visit_ref::exprs_in(e, &mut each);
                }
            }
            made.classes(cx)
        });
        is_held(cx, held, m)
    }

    /// Does generic function `g` write a value whose type its type arguments give, as text or as
    /// JSON, itself or through the functions and closures in it?
    fn writes(&self, cx: &Ctx, g: DefId) -> u8 {
        if cx.fn_info(g).generator.is_some() {
            // std's writers (std/encoding/json/generated.velt), whose code is made later.
            return match cx.fn_info(g).name.contains("writeJson") {
                true => JSON,
                false => 0,
            };
        }
        if let Some(&known) = self.writes.borrow().get(&g) {
            return known;
        }
        // One that calls itself adds nothing there.
        self.writes.borrow_mut().insert(g, 0);
        let Some(Some(Def::Fn(f))) = cx.defs.get(g.0 as usize) else {
            return 0;
        };
        let mut out = 0;
        crate::visit_ref::exprs(&f.body.block, &mut |e| match &e.kind {
            E::Closure(c) => out |= self.writes(cx, *c),
            E::Call { callee, args } if args.iter().any(|a| has_params(cx, a.ty)) => match callee {
                Callee::Intrinsic(
                    I::ToString | I::TemplateToString | I::ConcatToString | I::ErrorText,
                ) => out |= TEXT,
                Callee::Def(h, _) => out |= self.writes(cx, *h),
                _ => {}
            },
            _ => {}
        });
        self.writes.borrow_mut().insert(g, out);
        out
    }
}

/// The functions a program's own are among, without those of a finished unit, which are std's
/// (`crate::units`): asking one of those which module it is in would decode it.
fn own_fns<'a>(cx: &'a Ctx) -> impl Iterator<Item = DefId> + 'a {
    (cx.fn_defs.iter().copied()).filter(|d| d.0 >= cx.unit_base)
}

/// The types of the values the program makes an `any` of, and of those it makes interface values of.
#[derive(Default)]
pub(crate) struct Made {
    any: FxHashSet<TyId>,
    iface: FxHashSet<TyId>,
}

impl Made {
    /// Adds what `e` makes one of.
    pub(crate) fn note(&mut self, cx: &Ctx, e: &Expr) {
        match &e.kind {
            E::ToDyn { expr, .. } if cx.dynamic(e.ty).is_none() => self.iface.insert(expr.ty),
            E::ToDyn { expr, .. } => self.any.insert(expr.ty),
            E::Call {
                callee: Callee::Intrinsic(I::ToAny),
                args,
            } => args.first().is_some_and(|a| self.any.insert(a.ty)),
            _ => false,
        };
    }

    pub(crate) fn add(&mut self, other: Made) {
        self.any.extend(other.any);
        self.iface.extend(other.iface);
    }

    /// The classes whose objects an `any` may hold, itself or in what it holds.
    pub(crate) fn classes(self, cx: &Ctx) -> FxHashSet<DefId> {
        let Made { any, mut iface } = self;
        let (mut out, mut seen) = (FxHashSet::default(), FxHashSet::default());
        let mut todo: Vec<TyId> = any.into_iter().collect();
        while let Some(t) = todo.pop() {
            if !seen.insert(t) {
                continue;
            }
            match cx.ty.kind(t) {
                TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => todo.push(*e),
                TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => {
                    todo.extend([*a, *b]);
                }
                TyKind::Tuple(ts) => todo.extend(ts.iter().copied()),
                TyKind::Dyn(..) if cx.dynamic(t).is_none() => todo.extend(iface.drain()),
                TyKind::Adt(d, args) => {
                    todo.extend(args.iter().copied());
                    match cx.adt(*d) {
                        Some(a) => {
                            out.insert(*d);
                            todo.extend(a.fields.iter().map(|f| f.ty));
                            todo.extend(a.base);
                        }
                        None => {
                            let variants = cx.enum_info(*d).into_iter().flat_map(|e| &e.variants);
                            todo.extend(variants.flat_map(|v| v.payload.iter().copied()));
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }
}

/// Is an object that has method `m` one of the classes `held`, a class below or one above it?
pub(crate) fn is_held(cx: &Ctx, held: &FxHashSet<DefId>, m: DefId) -> bool {
    (cx.fn_info(m).owner)
        .is_none_or(|o| (held.iter()).any(|&c| cx.class_extends(c, o) || cx.class_extends(o, c)))
}

/// The value an `any` is made of where `e` makes one, else `e`.
fn given(e: &Expr) -> &Expr {
    match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(I::ToAny | I::Share),
            args,
        } => args.first().map_or(e, given),
        E::ToDyn { expr: x, .. } | E::Upcast(x) => given(x),
        _ => e,
    }
}

/// The class of the object that the `any` at `e` is made of there.
fn class_of(cx: &Ctx, e: &Expr) -> Option<DefId> {
    let of = given(e).ty;
    match cx.ty.kind(of) {
        TyKind::Adt(d, _) if cx.dynamic(of).is_none() => Some(*d),
        _ => None,
    }
}

/// The text of key `e`, where it is written out.
fn written(e: &Expr) -> Option<&str> {
    match &given(e).kind {
        E::Lit(Lit::Str(s)) => Some(s),
        _ => None,
    }
}

impl Summaries {
    /// The arguments of the call at `span` that a promise made by a method it runs on them without
    /// naming it may use.
    pub(super) fn hidden_promised(&self, span: Span) -> u64 {
        (self.dispatch.hidden(span).iter())
            .filter(|t| self.get(t.0).is_some_and(|s| s.promises & 1 != 0))
            .fold(0, |b, t| b | bit(t.1))
    }
}
