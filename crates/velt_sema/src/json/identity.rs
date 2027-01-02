//! How expressions show an object's identity apart from `===` ([`crate::object_copies`]): a
//! value converted to a dynamic type, compared through one, a `Map` or `Set` key (objects
//! compare by identity there) and the key of a weak operation.

use velt_common::Span;

use super::Need;
use crate::copy_flow::{self, CopyIndex, Store};
use crate::hir::{Callee, DefId, Expr, ExprKind as E, Intrinsic, Lit, TyId, TyKind};
use crate::object_copies::Seen;
use crate::types::Types;

/// What the looks of one program's bodies need.
pub(super) struct Looks<'a> {
    /// `Program::any_impl`: a `ToDyn` of it converts to a dynamic type.
    pub any_impl: Option<u32>,
    /// The prelude's `Proxy` class: a `Proxy` object made an `any` shows its target, which is
    /// an `any` already, and never its handler.
    pub proxy: Option<DefId>,
    /// The prelude's `JsonValue`, which holds what was read of a text or built with its own methods.
    pub json_value: Option<DefId>,
    pub tys: &'a Types,
    /// The copies made so far (span and converted-to type), for [`copy_flow::sources`].
    pub copies: &'a CopyIndex,
    /// The function being visited.
    pub f: DefId,
    /// `Copies::dyn_sources.len()` before this pass: the index of `sources[0]` there.
    pub first: usize,
    /// Where the value of each dynamic conversion seen may come from (`Seen::Dynamic`).
    pub sources: Vec<Vec<Store>>,
    /// The functions that test (`false`) or read (`true`) key argument 1 of their dynamic
    /// argument 0: `Reflect.has`, `Reflect.get` and the hooks of `Object.hasOwn` of an `any`.
    pub keyed: Vec<(DefId, bool)>,
    /// `Copies::in_keys`, with the keys tested here added (`Seen::In`).
    pub in_keys: Vec<String>,
    /// The index of each of `in_keys`, filled as keys are looked up.
    pub key_at: rustc_hash::FxHashMap<String, u32>,
    /// The std hooks that list the keys of their argument number `.1`, a dynamic value
    /// (`Object.values`, `Object.entries` and a spread of an `any`): each call is `Seen::Keys`.
    pub listers: Vec<(DefId, usize)>,
    /// `Copies::dyn_looks` found here.
    pub dyn_looks: Vec<(Span, u32)>,
}

impl Looks<'_> {
    /// Record the looks of `e` in `direct`.
    pub(super) fn uses(&mut self, direct: &mut Vec<(TyId, Span, Need)>, e: &Expr) {
        match &e.kind {
            E::ToDyn { expr, impl_index } if Some(*impl_index) == self.any_impl => {
                if matches!(self.tys.kind(expr.ty), TyKind::Adt(d, _) if Some(*d) == self.proxy)
                    || self.primitive(expr.ty)
                {
                    return;
                }
                let i = (self.first + self.sources.len()) as u32;
                self.sources
                    .push(copy_flow::sources(self.f, expr, self.copies));
                direct.push((expr.ty, e.span, Need::Seen(Seen::Dynamic(i))));
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyTo),
                ..
            } if !self.primitive(e.ty) => {
                direct.push((e.ty, e.span, Need::Seen(Seen::FromDynamic)));
            }
            // `k in x` of a dynamic value (`any`, a proxy) or of a `T` boxed as one
            // (`generic_in`), and `Reflect.has(x, k)`: a test for a key at the boxed value's
            // type (each instance's), or at whatever the dynamic value may hold.
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyHas),
                args,
            } => {
                if let [o, k, ..] = &args[..] {
                    if let Some(x) = self.looked_at(o, e.span) {
                        self.in_look(direct, (x.ty, k), e.span, false);
                    }
                }
            }
            // `x.k` / `x[k]` of a dynamic value, or of one boxed as it: a read of the key, which a
            // copy that lacks it answers `undefined`.
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyGet),
                args,
            } => {
                if let [o, k, ..] = &args[..] {
                    if let Some(x) = self.looked_at(o, e.span) {
                        self.in_look(direct, (x.ty, k), e.span, true);
                    }
                }
            }
            // `Reflect.has(x, k)` and `Object.hasOwn(x, k)` test the key as `k in x` does;
            // `Reflect.get(x, k)` reads it as `x[k]` does.
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } if self.keyed.iter().any(|f| f.0 == *d) => {
                let read = self.keyed.iter().any(|f| f.0 == *d && f.1);
                if let [o, k, ..] = &args[..] {
                    if let Some(x) = self.looked_at(o, e.span) {
                        self.in_look(direct, (x.ty, k), e.span, read);
                    }
                }
            }
            // `Object.keys(x)` (and `for...in`) of a dynamic value, or of one boxed as it, and
            // the other listings of one std's hooks make.
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyKeys),
                args,
            } => {
                if let Some(x) = args.first().and_then(|o| self.looked_at(o, e.span)) {
                    direct.push((x.ty, e.span, Need::Seen(Seen::Keys)));
                }
            }
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } if self.listers.iter().any(|l| l.0 == *d) => {
                let at = self.listers.iter().find(|l| l.0 == *d).map_or(0, |l| l.1);
                if let Some(x) = args.get(at).and_then(|o| self.looked_at(o, e.span)) {
                    direct.push((x.ty, e.span, Need::Seen(Seen::Keys)));
                }
            }
            E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } => {
                let (how, keys) = match i {
                    // A comparison with a primitive (`x !== undefined`, `k === "a"`) never
                    // compares two objects.
                    Intrinsic::AnyStrictEq | Intrinsic::AnyLooseEq => {
                        if args.iter().any(|a| self.primitive_operand(a)) {
                            return;
                        }
                        // Nor does one of two `JsonValue`s, which hold no object of the program.
                        if args.iter().all(|a| self.json_operand(a)) {
                            return;
                        }
                        (Seen::Identity, &args[..])
                    }
                    // The map's id comes first; `set` has the value last, which is no key.
                    Intrinsic::WeakMapSet
                    | Intrinsic::WeakMapGet
                    | Intrinsic::WeakMapHas
                    | Intrinsic::WeakMapDelete => (Seen::Key, args.get(1..2).unwrap_or(&[])),
                    Intrinsic::WeakRefNew => (Seen::Key, &args[..]),
                    // Hashing a key of std's `Map` (and so `Set`).
                    Intrinsic::Hash => (Seen::Key, &args[..]),
                    // The secret, a number, comes second.
                    Intrinsic::HashBySecret => (Seen::Key, args.get(..1).unwrap_or(&[])),
                    _ => return,
                };
                for a in keys {
                    direct.push((a.ty, a.span, Need::Seen(how)));
                }
            }
            _ => {}
        }
    }

    /// The value an operation (at `span`) on the dynamic operand `o` looks at: the one it boxes,
    /// or `o` itself; `None` for a primitive, which holds no object. Where `o` itself is looked
    /// at, where its value may come from is recorded (`Copies::dyn_looks`). (A proxy's target
    /// reaches the heap in `copy_flow`, so a proxy may hold any copy.)
    fn looked_at<'e>(&mut self, o: &'e Expr, span: Span) -> Option<&'e Expr> {
        if let Some(x) = self.boxed(o) {
            return (!self.primitive(x.ty)).then_some(x);
        }
        let x = unshared(o);
        if self.primitive(x.ty) {
            return None;
        }
        let i = (self.first + self.sources.len()) as u32;
        self.sources
            .push(copy_flow::sources(self.f, x, self.copies));
        self.dyn_looks.push((span, i));
        Some(x)
    }

    /// The value `e` boxes as an `any` (also shared first), if it is such a conversion.
    fn boxed<'e>(&self, e: &'e Expr) -> Option<&'e Expr> {
        match &e.kind {
            E::ToDyn { expr, impl_index } if Some(*impl_index) == self.any_impl => {
                Some(unshared(expr))
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } => args.first().and_then(|x| self.boxed(x)),
            // A union boxed member by member (`union_to_common`: `match (u) { V(m) => m as any,
            // ... }`): the union value, whose members' copies the look reaches (`T | C`).
            E::Match { scrutinee, arms } => {
                let member = |a: &crate::hir::Arm| {
                    (self.boxed(&a.body)).is_some_and(|x| matches!(x.kind, E::Local(..)))
                };
                arms.iter().any(member).then(|| unshared(scrutinee))
            }
            _ => None,
        }
    }

    /// A test of a value of type `t` for key `k`: one named by a string literal is
    /// `Seen::In`, any other a key known only at run time (`Seen::InAny`); for a read of the
    /// key (`read`), `Seen::Read` and `Seen::ReadAny`. A symbol names no field.
    fn in_look(
        &mut self,
        direct: &mut Vec<(TyId, Span, Need)>,
        (t, k): (TyId, &Expr),
        span: Span,
        read: bool,
    ) {
        let mut k = self.boxed(k).unwrap_or(unshared(k));
        // A key passed as a union member (`Object.hasOwn`'s `string | symbol`): the member.
        while let E::Variant { args, .. } = &k.kind {
            match &args[..] {
                [m] => k = unshared(m),
                _ => break,
            }
        }
        let how = match &k.kind {
            E::Lit(Lit::Str(s)) => {
                let i = self.key_index(s);
                match read {
                    true => Seen::Read(i),
                    false => Seen::In(i),
                }
            }
            _ if matches!(self.tys.kind(k.ty), TyKind::Symbol) => return,
            _ if read => Seen::ReadAny,
            _ => Seen::InAny,
        };
        direct.push((t, span, Need::Seen(how)));
    }

    /// The index of key `s` in `in_keys`, added if new.
    fn key_index(&mut self, s: &str) -> u32 {
        for (i, k) in self.in_keys.iter().enumerate().skip(self.key_at.len()) {
            self.key_at.insert(k.clone(), i as u32);
        }
        if let Some(&i) = self.key_at.get(s) {
            return i;
        }
        let i = self.in_keys.len() as u32;
        self.in_keys.push(s.to_string());
        self.key_at.insert(s.to_string(), i);
        i
    }

    /// Is `t` a type whose values are no objects (`boolean`, numbers, `string`, `void`, and
    /// those or-null)?
    fn primitive(&self, t: TyId) -> bool {
        match self.tys.kind(t) {
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Str | TyKind::Unit => true,
            TyKind::Never => true,
            TyKind::Option(x, _) => self.primitive(*x),
            _ => false,
        }
    }

    /// Is the `any` operand `a` a value made dynamic of a type that has only `JsonValue`s and primitives?
    fn json_operand(&self, a: &Expr) -> bool {
        match &a.kind {
            E::ToDyn { expr, .. } => self.json_only(expr.ty),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } => args.first().is_some_and(|x| self.json_operand(x)),
            // A union, member by member (as in `boxed`).
            E::Match { arms, .. } => arms.iter().all(|a| self.json_operand(&a.body)),
            _ => self.primitive_operand(a),
        }
    }

    fn json_only(&self, t: TyId) -> bool {
        match self.tys.kind(t) {
            TyKind::Adt(d, _) => Some(*d) == self.json_value,
            TyKind::Option(x, _) => self.json_only(*x),
            _ => self.primitive(t),
        }
    }

    /// Is the `any` operand `a` a literal or a primitive made dynamic?
    fn primitive_operand(&self, a: &Expr) -> bool {
        match &a.kind {
            E::Lit(
                Lit::Null | Lit::Unit | Lit::Int(_) | Lit::Float(_) | Lit::Str(_) | Lit::Bool(_),
            ) => true,
            E::ToDyn { expr, .. } => self.primitive_operand(expr) || self.primitive(expr.ty),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } => args.first().is_some_and(|x| self.primitive_operand(x)),
            _ => false,
        }
    }
}

/// `Looks::listers`: std's hooks behind `Object.values`, `Object.entries` and a spread of an
/// `any` (`velt_common::std_hooks`), and `Reflect.ownKeys`, with the argument each lists the
/// keys of.
pub(super) fn listers(cx: &crate::ctx::Ctx) -> Vec<(DefId, usize)> {
    let reflect = crate::copy_flow::reflect_listers(cx)
        .into_iter()
        .map(|d| (d, 0));
    use velt_common::std_hook;
    let hooks = [
        (std_hook!(any_values), 0),
        (std_hook!(any_entries), 0),
        (std_hook!(any_values_proxy), 0),
        (std_hook!(any_entries_proxy), 0),
        (std_hook!(spread_any), 1),
        (std_hook!(spread_any_proxy), 1),
    ];
    (hooks.into_iter())
        .filter_map(|(h, at)| match cx.std_def(h) {
            Some(crate::ctx::Item::Def(d)) => Some((d, at)),
            _ => None,
        })
        .chain(reflect)
        .collect()
}

/// A call of a generated function (`declare generated`): its code looks at the shape of each of
/// its type arguments, as `JSON.stringify` (whose writer std generates) does when it writes a
/// value, so a copy of an object type's value shows there (`object_copies`).
pub(super) fn generated_look(
    generated: &rustc_hash::FxHashSet<crate::hir::DefId>,
    e: &crate::hir::Expr,
    direct: &mut Vec<(crate::hir::TyId, velt_common::Span, super::Need)>,
) {
    if let crate::hir::ExprKind::Call {
        callee: crate::hir::Callee::Def(d, targs),
        ..
    } = &e.kind
    {
        if generated.contains(d) {
            let seen = super::Need::Seen(crate::object_copies::Seen::Serialized);
            direct.extend(targs.iter().map(|t| (*t, e.span, seen)));
        }
    }
}

/// `e` without the `Share` around it.
pub(super) fn unshared(e: &Expr) -> &Expr {
    match &e.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } if args.len() == 1 => unshared(&args[0]),
        _ => e,
    }
}
