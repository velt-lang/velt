//! The operations of std's that velt_sema marks as ones that may throw, whatever the type, and what
//! lowering leaves out for a class.

use velt_sema::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic as I, LogicOp, Mentions, TyId, TyKind, UnOp,
};

use super::super::standing::shape;
use super::{record_views, Scan, Source};

impl Scan<'_, '_> {
    /// Is it a call of one of std's functions whose own body has what throws, by the type it is given:
    /// `JSON.stringify` (generated.rs)? Or an operation on a record of a type no view has
    /// (record_views.rs)? velt_sema marks each in a program that has one that may throw.
    pub(super) fn says_itself(&self, callee: &Callee, args: &[Expr]) -> bool {
        let Callee::Def(d, _) = callee else {
            return false;
        };
        let Def::Fn(f) = self.p.def(*d) else {
            return false;
        };
        use velt_common::std_hooks::{is_json_fault, is_text_fault};
        if is_text_fault(&f.name) {
            return is_json_fault(&f.name);
        }
        velt_sema::record_traps::record_method(&f.name).is_some()
            && (self.records.zip(args.first()))
                .is_some_and(|(v, r)| record_views::never(self.p, v, r.ty))
    }

    /// Intrinsic `i` of `args` may run the methods that copy a class instance whole, for an object that
    /// keeps the keys its type hides (whole_copies.rs).
    pub(super) fn copies_whole(&mut self, i: I, args: &[Expr]) {
        let copies = &self.p.whole_copies;
        if copies.is_empty() || !matches!(i, I::WholeSource | I::SpreadObject) {
            return;
        }
        for a in args {
            match self.p.types.kind(a.ty) {
                TyKind::Adt(d, targs) => {
                    if let Some((m, ..)) = copies.get(d) {
                        self.source(Source::Fn(*m, targs.clone()));
                    }
                }
                // A type parameter's: of any class.
                _ if self.p.types.may_mention(a.ty, Mentions::PARAM) => {
                    let mut all: Vec<DefId> = copies.values().map(|c| c.0).collect();
                    all.sort_unstable();
                    for m in all {
                        self.source(match self.p.def(m) {
                            Def::Fn(f) if f.generics == 0 => Source::Fn(m, vec![]),
                            _ => Source::Always,
                        });
                    }
                }
                _ => {}
            }
        }
    }

    /// Is `cond` false in this program, so that lowering leaves out what it guards
    /// (`FnLower::const_cond`): `!isExactClass(x)` of a class nothing extends, or `keepsKeys(x)` of a type
    /// none of whose objects keeps a key it lacks (extra_keys.rs)?
    pub(super) fn known_false(&self, cond: &Expr) -> bool {
        match &cond.kind {
            E::Logical {
                op: LogicOp::Or,
                lhs,
                rhs,
            } => self.known_false(lhs) && self.known_false(rhs),
            E::Unary {
                op: UnOp::Not,
                expr,
            } => matches!(self.asked_class(expr, I::IsExactClass), Some(d) if !self.extended(d)),
            _ => matches!(self.asked_class(cond, I::KeepsKeys), Some(d) if !self.keeps_keys(d)),
        }
    }

    /// The definition of the type of `x`, where `e` is the intrinsic `i` of an `x`.
    fn asked_class(&self, e: &Expr, i: I) -> Option<DefId> {
        match &e.kind {
            E::Call {
                callee: Callee::Intrinsic(is),
                args,
            } if *is == i => match self.p.types.kind(args.first()?.ty) {
                TyKind::Adt(d, _) => Some(*d),
                _ => None,
            },
            _ => None,
        }
    }

    fn extended(&self, d: DefId) -> bool {
        let is = |t: TyId| matches!(self.p.types.kind(t), TyKind::Adt(b, _) if *b == d);
        (self.p.defs.iter()).any(|a| matches!(a, Def::Adt(a) if a.base.is_some_and(is)))
    }

    /// May an object of `d`, or of a type of the same fields that lowering has for it, keep a key?
    fn keeps_keys(&self, d: DefId) -> bool {
        let names = |d: DefId| match self.p.def(d) {
            Def::Adt(a) => shape(a),
            _ => vec![],
        };
        let own = names(d);
        (self.p.extra_keys.iter()).any(|&k| k == d || names(k) == own)
    }

    /// What the operation `e` on a record that velt_sema marks throws, where the record is of a type
    /// parameter's values: as each instance says.
    pub(super) fn record_marked(&self, e: &Expr) -> Option<Source> {
        let E::Call {
            callee: Callee::Def(d, _),
            args,
        } = &e.kind
        else {
            return None;
        };
        let Def::Fn(f) = self.p.def(*d) else {
            return None;
        };
        velt_sema::record_traps::record_method(&f.name)?;
        let r = args.first()?;
        let own = self.p.types.may_mention(r.ty, Mentions::PARAM)
            && record_views::record_value(|d| self.p.def(d), &self.p.types, r.ty).is_some();
        (self.records.is_some() && own).then_some(Source::Refused(r.ty))
    }

    /// Does a `match` on a value of type `t` read the tag of the object it is a view of
    /// (live_tags.rs)? A field of another object, which may be an accessor, or hold what is no tag.
    /// Only of a union with a member that has a field of a name whose literals the program writes.
    pub(super) fn asks_tag(&self, t: TyId) -> bool {
        let p = self.p;
        let views = &p.object_views;
        let proxied = views.proxied_tags.iter().map(|(_, n)| n);
        let tags: Vec<&String> = (views.tested.iter().map(|(.., n)| n).chain(proxied)).collect();
        let t = match p.types.kind(t) {
            TyKind::Option(x, _) => *x,
            _ => t,
        };
        let TyKind::Adt(d, _) = p.types.kind(t) else {
            return false;
        };
        let Def::Enum(e) = p.def(*d) else {
            return false;
        };
        let written = |m: TyId| match p.types.kind(m) {
            TyKind::Adt(d, _) => match p.def(*d) {
                Def::Adt(a) => (a.fields.iter()).any(|f| tags.iter().any(|n| **n == f.name)),
                _ => false,
            },
            TyKind::Param(_) => true,
            _ => false,
        };
        e.is_union
            && !tags.is_empty()
            && (e.variants.iter()).any(|v| v.payload.iter().any(|&m| written(m)))
    }
}
