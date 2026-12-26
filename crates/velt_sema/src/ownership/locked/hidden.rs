//! The program's methods that a call runs without naming them, for the checks of `with` callbacks:
//! - a value written as text runs its `toString`, as JSON its `toJSON`: by an intrinsic, by std's
//!   generated writer, or in a generic function given the value (`xs.join()`, a helper around
//!   `JSON.stringify`);
//! - a member read, written or called through an `any` runs a getter, a setter or a method.
//!
//! What `` `${x}` `` runs of an `x` whose class is known is a call by name already
//! (`body/expr`), and a member read by a key that is not written out is not followed.

use std::cell::{OnceCell, RefCell};

use rustc_hash::FxHashMap;
use velt_common::Span;

use super::summary::{bit, Summaries};
use crate::body::expr::iface_adapt::has_params;
use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic as I, Lit, TyKind};
use crate::replaced_holders::implicit::Implicit;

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
    /// How each generic function writes a value whose type its type arguments give.
    writes: RefCell<FxHashMap<DefId, u8>>,
}

impl Hidden {
    fn named<'a>(&'a self, cx: &Ctx, name: &str) -> &'a [DefId] {
        let methods = self.methods.get_or_init(|| {
            let mut out: FxHashMap<String, Vec<DefId>> = FxHashMap::default();
            for &d in &cx.fn_defs {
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
                I::AnyGet | I::AnyCall | I::AnySet => return self.member(cx, *i, args),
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
            // A method of the program may be on any object an `any` holds.
            let of = given(a);
            if cx.dynamic(of.ty).is_some() {
                let all = names.iter().flat_map(|n| self.named(cx, n));
                out.extend(all.map(|&d| (d, i)));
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
