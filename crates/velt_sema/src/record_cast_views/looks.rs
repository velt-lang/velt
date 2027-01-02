//! Which uses of a variable that holds a record as an `any` see a write to one of its entries
//! ([`super::held`]): not a read of another entry (`v.quiet` after a write of `n`), a test of the
//! variable itself (`v == null`, `typeof v`), or a conversion to a type without the entry.

use velt_common::Span;

use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Callee, Expr, ExprKind as E, Intrinsic, Lit, LocalId, TyId, TyKind};

/// The keys from what a variable holds to a member within it; `None`: one known only at run time.
pub(super) type Keys = Vec<Option<String>>;

/// What is done with the member a use reads.
#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    /// Anything: it may be looked at whole.
    Taken,
    /// Only a test of itself.
    Tested,
    /// A conversion to this type.
    To(TyId),
}

/// A use of a variable.
#[derive(Clone)]
pub(super) struct Look {
    pub at: Span,
    keys: Keys,
    how: How,
}

/// May the keys `a` and `b` be one?
fn same(a: &Option<String>, b: &Option<String>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a == b,
        // An array's `length` is none of its elements.
        (Some(k), None) | (None, Some(k)) => k != "length",
        (None, None) => true,
    }
}

impl Look {
    /// The use of a whole variable at `at`.
    pub fn whole(at: Span) -> Look {
        Look {
            at,
            keys: vec![],
            how: How::Taken,
        }
    }

    /// Is it of a member, or a member of one?
    pub fn is_part(&self) -> bool {
        !self.keys.is_empty()
    }

    /// Is it no more than a test or a conversion to an object type?
    pub fn is_small(&self) -> bool {
        self.how != How::Taken
    }

    /// May it see a write to the entry at `to`? `views`: the types whose conversions are views, which
    /// have the entries the type doesn't name too.
    pub fn sees(&self, cx: &Ctx, to: &Keys, views: &dyn Fn(TyId) -> bool) -> bool {
        if !self.keys.iter().zip(to).all(|(a, b)| same(a, b)) {
            return false;
        }
        let Some(next) = to.get(self.keys.len()) else {
            return true;
        };
        match (self.how, next) {
            (How::Taken, _) => true,
            (How::Tested, _) => false,
            (How::To(t), Some(name)) => views(t) || !cx.is_object_type(t) || cx.has_field(t, name),
            (How::To(_), None) => true,
        }
    }
}

/// `t`, or what a promise of that type gives.
pub(super) fn given(cx: &Ctx, t: TyId) -> TyId {
    let t = cx.present(t);
    match cx.ty.kind(t) {
        TyKind::Promise(of, _) => cx.present(*of),
        _ => t,
    }
}

/// Is `t` a dynamic type, or that of a promise of one?
pub(super) fn gives_dynamic(cx: &Ctx, t: TyId) -> bool {
    cx.dynamic(given(cx, t)).is_some()
}

/// The key `e` is, where it is known.
pub(super) fn key(e: &Expr) -> Option<String> {
    match &e.kind {
        E::Lit(Lit::Str(s)) => Some(s.clone()),
        E::Lit(Lit::Float(n)) => Some(n.to_string()),
        E::Lit(Lit::Int(n)) => Some(n.to_string()),
        E::ToDyn { expr, .. } => key(expr),
        _ => None,
    }
}

/// The object a member is read of by `e`, and the member's key.
pub(super) fn member<'e>(cx: &Ctx, e: &'e Expr) -> Option<(&'e Expr, Option<String>)> {
    let E::Call { callee, args } = &e.kind else {
        return None;
    };
    let [base, k, ..] = args.as_slice() else {
        return None;
    };
    let reads = match callee {
        Callee::Intrinsic(Intrinsic::AnyGet | Intrinsic::AnyIndex) => true,
        Callee::Def(d, _) if std_def(cx, *d) && cx.view_record(base.ty).is_some() => {
            let read = [
                velt_common::std_key!(record_get),
                velt_common::std_key!(record_at),
            ];
            match cx.info.get(d.0 as usize) {
                Some(DefInfo::Fn(f)) => {
                    (f.name.rsplit_once('.')).is_some_and(|n| read.contains(&n.1))
                }
                _ => false,
            }
        }
        _ => false,
    };
    reads.then(|| (base, key(k)))
}

/// The variable `e` reads, where, and the keys to the member of it that `e` is.
pub(super) fn path(cx: &Ctx, e: &Expr) -> Option<(LocalId, Span, Keys)> {
    match &e.kind {
        E::Local(l, _) => Some((*l, e.span, vec![])),
        E::WrapSome(x) | E::UnwrapSome(x, _) => path(cx, x),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } => path(cx, args.first()?),
        // An `unknown` as an `any`, and the other way.
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo),
            args,
        } if cx.dynamic(e.ty).is_some() => path(cx, args.first()?),
        _ => {
            let (base, k) = member(cx, e)?;
            let (l, at, mut keys) = path(cx, base)?;
            keys.push(k);
            Some((l, at, keys))
        }
    }
}

/// Does `i` only test the value it is given?
fn tests_one(i: Intrinsic) -> bool {
    matches!(
        i,
        Intrinsic::AnyTypeof
            | Intrinsic::AnyTruthy
            | Intrinsic::AnyIsPromise
            | Intrinsic::AnyIsArray
            | Intrinsic::AnyIsBuffer
            | Intrinsic::AnyIsList
    )
}

/// Does `callee` only test what it is given?
pub(super) fn tests(callee: &Callee) -> bool {
    let compares = [
        Intrinsic::AnyStrictEq,
        Intrinsic::AnyLooseEq,
        Intrinsic::AnyHas,
    ];
    matches!(callee, Callee::Intrinsic(i) if tests_one(*i) || compares.contains(i))
}

/// The uses of variables that `e` makes of its operands or is itself.
pub(super) fn looks(cx: &Ctx, e: &Expr) -> Vec<Look> {
    let look = |x: &Expr, how: How| {
        let (_, at, keys) = path(cx, x)?;
        Some(Look { at, keys, how })
    };
    let E::Call { callee, args } = &e.kind else {
        return vec![];
    };
    let first = |how: How| {
        args.first()
            .and_then(|x| look(x, how))
            .into_iter()
            .collect()
    };
    match callee {
        Callee::Intrinsic(i) if tests_one(*i) => first(How::Tested),
        Callee::Intrinsic(Intrinsic::AnyStrictEq | Intrinsic::AnyLooseEq) => {
            args.iter().filter_map(|x| look(x, How::Tested)).collect()
        }
        Callee::Intrinsic(Intrinsic::AnyHas) => {
            let mut out: Vec<Look> = first(How::Tested);
            for l in &mut out {
                l.keys.push(args.get(1).and_then(key));
            }
            out
        }
        Callee::Intrinsic(Intrinsic::AnyTo) if gives_dynamic(cx, e.ty) => first(How::Taken),
        Callee::Intrinsic(Intrinsic::AnyTo) => first(How::To(cx.present(e.ty))),
        _ if member(cx, e).is_some() => look(e, How::Taken).into_iter().collect(),
        _ => vec![],
    }
}
