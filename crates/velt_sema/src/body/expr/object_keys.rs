//! TypeScript's `Object.keys`, `Object.values` and `Object.entries` (the prelude's `Object`,
//! std/prelude/record.velt), checked here rather than as ordinary generic calls:
//!
//! - `Object.keys(x)` accepts any object, as in TypeScript (issue #230), and returns a
//!   `string[]`: a record's keys in insertion order (`r[RECORD_KEY_NAMES]()`), or the field names of an
//!   object type, struct or class instance in declaration order (base class fields first, as
//!   JS defines them). The names are known statically; only an optional field of a struct or
//!   object type (`b?: T`) is tested at run time, and listed while it is present, as
//!   `JSON.stringify` writes it: not null, or for `b?: T | null` its presence flag (a present
//!   `null` is listed). A class field is always listed, optional or not, as TS-compiled classes
//!   define every field.
//! - `Object.values(r)` / `Object.entries(r)` of a `Record` (an object literal is read as one,
//!   `record_literal.rs`), and of another object (`object_values.rs`).
//!
//! A value of a class with subclasses may hold a subclass instance, whose own fields JS lists
//! too: the names are chosen by the dynamic class, testing the subclasses deepest first
//! (`PatKind::InstanceOf`, a vtable read; `expr::downcast`). An interface value is tested the
//! same way against every class whose instances it can hold.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::setters::synth;
use crate::body::{FnCx, Want};
use crate::ctx::Item;
use crate::hir::{self, AdtKind, DefId, ExprKind as H, PatKind as P, TyId, TyKind};
use crate::hook_calls::{self as hooks, ty, HookTy};
use crate::units::asked::Question;

/// What `Object.values` and `Object.entries` take, for a value they don't.
const VALUES_NOTE: &str = "they take an object, a class or struct instance or a `Record`; a `Map` has `m.values()` and `m.entries()`";

/// The start of the error for an `Object.keys` argument that has no keys.
const NOT_AN_OBJECT: &str =
    "`Object.keys` lists the keys of an object, a class or struct instance or a `Record`";

/// A key of an object type: its name, whether it is listed only while present, and whether its
/// presence is a flag (`b?: T | null`, `hir::FieldDef::presence`) rather than "not null".
pub(super) struct Key {
    pub(super) name: String,
    pub(super) optional: bool,
    presence: bool,
}

impl FnCx<'_, '_> {
    /// `for (const k in r) body` over an open record (`Record<string, V>`) or an `any` (a delete
    /// through it removes a property), written with an object expression that is safe to
    /// evaluate again: the body starting with `if (!r[RECORD_HAS](k)) continue;` (`k in r` for
    /// an `any`), so that a key deleted during the loop is not visited, as in JavaScript. `None`
    /// for any other loop.
    pub(crate) fn for_in_presence_test(
        &mut self,
        pattern: &ast::Pattern,
        iter: &ast::Expr,
        body: &ast::Block,
    ) -> Option<ast::Block> {
        let ast::ExprKind::Call { callee, args, .. } = &iter.kind else {
            return None;
        };
        let (ast::ExprKind::Member { prop, .. }, [obj], ast::PatternKind::Ident(k)) =
            (&callee.kind, args.as_slice(), &pattern.kind)
        else {
            return None;
        };
        if callee.span.lo != callee.span.hi || prop.name != "keys" || !reevaluable(obj) {
            return None;
        }
        // The object's type, checked as a try (rolled back).
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let diags = self.cx.diags.len();
        let temps = self.call_temps.len();
        let ty = self.expr(obj, None, Want::Borrow).ty;
        mark.rollback(self.cx);
        self.cx.diags.truncate(diags);
        self.call_temps.truncate(temps);
        self.restore_trial_frames(frames);
        let empty = velt_common::Span::new(iter.span.file, iter.span.lo, iter.span.lo);
        let e = |kind| ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind,
            span: empty,
        };
        let has = match self.record_args(ty) {
            Some((key, _)) if key != self.cx.ty.str_ => return None,
            Some(_) => e(ast::ExprKind::Call {
                callee: Box::new(e(ast::ExprKind::Member {
                    object: Box::new(obj.clone()),
                    prop: ast::Ident {
                        name: velt_common::std_key!(record_has).to_string(),
                        span: empty,
                    },
                    optional: false,
                })),
                type_args: vec![],
                args: vec![e(ast::ExprKind::Ident(k.clone()))],
                optional: false,
            }),
            // An `any`, whose properties a `delete` through it may remove (a function's, an
            // object's optional field): `if (!(k in o)) continue;`.
            None if self.cx.dynamic(ty) == Some(crate::any::Dynamic::Any) => {
                e(ast::ExprKind::Binary {
                    op: ast::BinaryOp::In,
                    lhs: Box::new(e(ast::ExprKind::Ident(k.clone()))),
                    rhs: Box::new(obj.clone()),
                })
            }
            None => return None,
        };
        let test = ast::Stmt {
            kind: ast::StmtKind::If {
                cond: e(ast::ExprKind::Unary {
                    op: ast::UnaryOp::Not,
                    expr: Box::new(has),
                }),
                then: ast::Block {
                    stmts: vec![ast::Stmt {
                        kind: ast::StmtKind::Continue(None),
                        span: empty,
                    }],
                    span: empty,
                },
                els: None,
            },
            span: empty,
        };
        let mut stmts = Vec::with_capacity(body.stmts.len() + 1);
        stmts.push(test);
        stmts.extend(body.stmts.iter().cloned());
        Some(ast::Block {
            stmts,
            span: body.span,
        })
    }

    /// `Object.keys(x)`, `Object.values(x)` or `Object.entries(x)` of the prelude's `Object`
    /// (`None`: another call, or an object literal for `values` / `entries`, which the generic
    /// signature reads as a record).
    pub(crate) fn object_helper_call(
        &mut self,
        callee: &ast::Expr,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        span: Span,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } = &callee.kind
        else {
            return None;
        };
        let (ast::ExprKind::Ident(o), [arg], true) = (&object.kind, args, type_args.is_empty())
        else {
            return None;
        };
        let keys = prop.name == "keys";
        self.instance_arg(arg);
        // `for (const k in o)` is a loop over the built-in `Object.keys(o)`, whose callee the
        // parser writes with an empty span, whatever `Object` names here.
        let for_in = keys && callee.span.lo == callee.span.hi;
        if crate::global_this::global_spelling(&o.name) != "Object"
            || (!for_in && self.is_local_name(&o.name))
        {
            return None;
        }
        if !keys && !matches!(prop.name.as_str(), "values" | "entries") {
            return None;
        }
        // Read as a record, whose values have one type.
        if !keys && is_object_lit(arg) && !self.mixed_values(arg) {
            return None;
        }
        let prelude = self.cx.prelude_adt("Object")?;
        match self.cx.lookup_item_at(self.module, "Object", o.span) {
            _ if for_in => {}
            Some(Item::Def(d)) if d == prelude => {}
            _ => return None,
        }
        if let Some(h) = self.union_listed(callee, arg, span) {
            return Some(h);
        }
        if !keys {
            let h = (self.any_values(&prop.name, arg, span))
                .or_else(|| self.object_values(callee, &prop.name, arg, span));
            if h.is_some() {
                return h;
            }
        } else if reevaluable(arg) {
            let call = super::setters::synth(
                ast::ExprKind::Call {
                    callee: Box::new(callee.clone()),
                    type_args: vec![],
                    args: args.to_vec(),
                    optional: false,
                },
                span,
            );
            if let Some(h) = self.proxy_keys(call, arg) {
                return Some(h);
            }
        } else if self.typed_proxy_once(arg) {
            // `Object.keys(f())` of a typed proxy: the operand once, then as above.
            let callee = callee.clone();
            return Some(self.operand_once(arg, span, |cx, t| {
                let call = super::setters::synth(
                    ast::ExprKind::Call {
                        callee: Box::new(callee),
                        type_args: vec![],
                        args: vec![t.clone()],
                        optional: false,
                    },
                    span,
                );
                cx.expr(&call, None, Want::Move)
            }));
        }
        let obj = self.expr(arg, None, Want::Borrow);
        let obj = self.read_shared(obj);
        if self.cx.ty.is_bottom(obj.ty) {
            return Some(self.bottom_operand(vec![], obj, span));
        }
        Some(if keys {
            let mark = self.cx.diags.len();
            let h = self.object_keys(obj, span);
            // `for (const k in o)` is parsed as a loop over `Object.keys(o)` whose callee has an
            // empty span: say what the loop needs (TypeScript's TS2407).
            if for_in {
                for d in &mut self.cx.diags[mark..] {
                    if let Some(found) = d.message.strip_prefix(NOT_AN_OBJECT) {
                        d.message = format!("the object of a `for...in` loop must be an object, a class or struct instance or a `Record`{found}");
                    }
                }
            }
            h
        } else {
            self.record_values(obj, &prop.name, span)
        })
    }

    /// `Object.values(r)` / `Object.entries(r)` (`helper`) of a checked value.
    fn record_values(&mut self, obj: hir::Expr, helper: &str, span: Span) -> hir::Expr {
        if self.record_args(obj.ty).is_some() {
            let method = match helper {
                "values" => velt_common::std_key!(record_values),
                _ => velt_common::std_key!(record_entries),
            };
            return self.record_call(obj, method, &[], span);
        }
        let tn = self.cx.display(obj.ty);
        self.cx.error(
            Diagnostic::error(
                format!("`Object.{helper}` needs an object, found `{tn}`"),
                obj.span,
            )
            .with_note(VALUES_NOTE),
        );
        self.error_expr(span)
    }

    /// `Object.keys(obj)` of a checked value.
    pub(super) fn object_keys(&mut self, obj: hir::Expr, span: Span) -> hir::Expr {
        if self.record_args(obj.ty).is_some() {
            return self.record_call(obj, velt_common::std_key!(record_key_names), &[], span);
        }
        if self.part_caught(&obj) {
            let any = self.maybe_caught_as_any(obj);
            return self.any_keys(any, span);
        }
        match self.cx.dynamic(obj.ty) {
            // TypeScript takes `{}`, which an `unknown` is not (TS2345).
            Some(crate::any::Dynamic::Unknown) => {
                self.unknown_use_error(obj.span);
                return self.error_expr(span);
            }
            // The keys of the value an `any`, `object` or `Function` holds, listed at run time
            // through its descriptor (`Intrinsic::AnyKeys`).
            Some(_) => return self.any_keys(obj, span),
            None => {}
        }
        // A value of a type parameter (`T extends Record<string, V>`, `T & object`): the keys
        // of each instantiation's value, at run time.
        let mut obj = match self.generic_as_any(obj) {
            Ok(boxed) => return self.any_keys(boxed, span),
            Err(obj) => obj,
        };
        // A value of a class that only declares an optional field (`declare x?: T`, a bodyless
        // `m?(): T`), or that may hold an instance of such a subclass: the dynamic class lists
        // that key while present, as the keys of an `any` do. So for an error, whose class says
        // which keys it has (velt_vir `error_keys.rs`), and for an object of an interface a view
        // may have added a field to (#5791).
        if self.keyed_by_instance(obj.ty) || self.may_gain_keys(obj.ty) {
            if let Some(any) = self.any_ty() {
                let h = self.share_if_place(obj);
                match self.box_dynamic(h, any) {
                    Ok(boxed) => return self.any_keys(boxed, span),
                    Err(h) => obj = h,
                }
            }
        }
        // A function value: the enumerable properties a program gave it (velt_vir
        // `any_fn_props.rs`), listed through `any` as one held there.
        if matches!(
            self.cx.ty.kind(obj.ty),
            TyKind::FnPtr { .. } | TyKind::Closure(_)
        ) {
            if let Some(any) = self.any_ty() {
                let boxed = self.compared_operand(obj, any);
                return self.any_keys(boxed, span);
            }
        }
        self.cx
            .object_copies
            .observe(obj.ty, span, crate::object_copies::Seen::Keys);
        // An interface value lists the fields of the class it holds (none can hold anything
        // else: see `iface_classes`).
        let own = match self.cx.ty.kind(obj.ty) {
            // The interface of a literal with no expected type holds only that literal.
            TyKind::Dyn(i, _) if self.cx.literal_ifaces.contains(i) => {
                (self.cx.impls_asked(Question::Implementers(*i)).iter())
                    .find(|m| m.iface == *i)
                    .map(|m| m.ty)
            }
            _ => None,
        };
        let (keys, classes) = match self.cx.ty.kind(obj.ty).clone() {
            TyKind::Dyn(..) if own.is_some() => {
                let t = own.expect("ICE: a literal's own type");
                let Some(keys) = self.object_key_names(t, obj.span) else {
                    return self.error_expr(span);
                };
                (keys, None)
            }
            TyKind::Dyn(i, _) => match self.iface_classes(i, obj.ty, obj.span) {
                Some(classes) => (vec![], Some(classes)),
                None => return self.error_expr(span),
            },
            _ => {
                let Some(keys) = self.object_key_names(obj.ty, obj.span) else {
                    return self.error_expr(span);
                };
                (keys, self.class_subclasses(obj.ty))
            }
        };
        let str_array = self.cx.ty.array(self.cx.ty.str_);
        let (l, mode) = self.option_binding(&obj, obj.ty, "<keys>", false);
        let names = if keys.iter().any(|k| k.optional) {
            self.present_keys(l, &keys, str_array, span)
        } else if let Some(classes) = classes {
            self.dynamic_class_keys(l, obj.ty, &keys, classes, span)
        } else {
            self.name_array(&keys, span)
        };
        let names = self.keys_in_order(l, obj.ty, keys.len(), names, span);
        // `obj` is evaluated once, as written, then the names follow from its type.
        let pat = self.pat(P::Binding(l, mode), obj.ty, span);
        let arms = vec![hir::Arm {
            pat,
            guard: None,
            body: names,
        }];
        let kind = H::Match {
            scrutinee: Box::new(obj),
            arms,
        };
        self.mk(kind, str_array, span)
    }

    /// `names`, the keys of the value bound to `l` in declaration order, left to lowering when
    /// `ty` is a struct or object type with keys: the program's literals may write them in
    /// another order (`Intrinsic::KeysInOrder`, #1593), and an object converted from an `any` may
    /// have keys the type lacks (#5360). A class keeps its declaration order,
    /// as TS-compiled classes define every field in their constructor.
    fn keys_in_order(
        &mut self,
        l: hir::LocalId,
        ty: TyId,
        keys: usize,
        names: hir::Expr,
        span: Span,
    ) -> hir::Expr {
        let d = match self.cx.ty.kind(ty) {
            TyKind::Adt(d, _) => *d,
            _ => return names,
        };
        let ordered = (self.cx.adt(d)).is_some_and(|a| a.kind != AdtKind::Class && !a.c_struct);
        // A type without fields has keys only where its objects keep some.
        let some = |d| crate::extra_keys::keeps(self.cx, d);
        if !ordered || (keys == 0 && !some(d)) {
            return names;
        }
        let x = self.mk(H::Local(l, hir::UseMode::Borrow), ty, span);
        let str_array = names.ty;
        self.intrinsic(
            hir::Intrinsic::KeysInOrder(d),
            vec![x, names],
            str_array,
            span,
        )
    }

    /// `Object.keys(x)` of an `any`, `object` or `Function` `x`.
    fn any_keys(&mut self, mut obj: hir::Expr, span: Span) -> hir::Expr {
        crate::body::places::set_place_mode(&mut obj, hir::UseMode::Borrow);
        // A record's keys are its `[RECORD_KEY_NAMES]()`, called through the member slots.
        self.note_dyn_members();
        let str_array = self.cx.ty.array(self.cx.ty.str_);
        self.any_op(hir::Intrinsic::AnyKeys, vec![obj], str_array, span)
    }

    /// `Object.values(x)` / `Object.entries(x)` (`helper`) of an `any`, `object` or `Function`
    /// `x`: the hook `anyValues(x)` / `anyEntries(x)` (an `any[]` / `[string, any][]`,
    /// as TypeScript types them). `None`: `x` is not dynamic.
    pub(super) fn any_values(
        &mut self,
        helper: &str,
        arg: &ast::Expr,
        span: Span,
    ) -> Option<hir::Expr> {
        let t = self.trial_type(arg)?;
        let t = self.cx.ty.core(t).unwrap_or(t);
        let d = self.cx.dynamic(t)?;
        if d == crate::any::Dynamic::Unknown {
            self.expr(arg, None, Want::Borrow);
            self.unknown_use_error(arg.span);
            return Some(self.error_expr(span));
        }
        let x = ty::Any::of(arg.clone());
        let call = match (helper, self.uses_proxy()) {
            ("values", false) => hooks::any_values(x).ast(span),
            ("values", true) => hooks::any_values_proxy(x).ast(span),
            (_, false) => hooks::any_entries(x).ast(span),
            (_, true) => hooks::any_entries_proxy(x).ast(span),
        };
        // The keys and values are read through the value's descriptor.
        self.note_dyn_members();
        Some(self.expr(&call, None, Want::Move))
    }

    /// `["a", "b"]`.
    fn name_array(&mut self, keys: &[Key], span: Span) -> hir::Expr {
        let lits = keys.iter().map(|k| self.str_lit(&k.name, span)).collect();
        let str_array = self.cx.ty.array(self.cx.ty.str_);
        self.mk(H::ArrayLit(lits), str_array, span)
    }

    /// May a value of `t` (a class or an interface classes implement) hold an instance of a class
    /// whose keys are only known at run time: of one with a field it only declares
    /// (`FieldInfo::declared_only`), or of an error?
    fn keyed_by_instance(&mut self, t: TyId) -> bool {
        if self.partial_object_ty(t).is_some() {
            return true;
        }
        let error = self.cx.prelude_adt("Error");
        let declares = |cx: &crate::ctx::Ctx, d: DefId| {
            error.is_some_and(|e| d == e || cx.class_extends(d, e))
                || (cx.adt(d)).is_some_and(|a| a.fields.iter().any(|f| f.declared_only))
        };
        if let Some((d, _)) = self.cx.class_of(t) {
            let subs = self.class_subclasses(t).unwrap_or_default();
            return std::iter::once(d).chain(subs).any(|c| declares(self.cx, c));
        }
        let TyKind::Dyn(i, _) = self.cx.ty.kind(t).clone() else {
            return false;
        };
        let adts = self.cx.classes_asked(Question::Implementers(i)).clone();
        adts.into_iter().any(|d| {
            self.cx.adt(d).is_some_and(|a| a.kind == AdtKind::Class)
                && declares(self.cx, d)
                && self.holds_class(d, i)
        })
    }

    /// Is `t` the prelude's `Error` or a class that extends it?
    pub(super) fn is_error_class(&self, t: TyId) -> bool {
        let (Some((d, _)), Some(error)) = (self.cx.class_of(t), self.cx.prelude_adt("Error"))
        else {
            return false;
        };
        d == error || self.cx.class_extends(d, error)
    }

    /// The subclasses of class type `t`, deepest first (`None`: not a class, or no subclasses).
    pub(in crate::body) fn class_subclasses(&self, t: TyId) -> Option<Vec<DefId>> {
        let (d, _) = self.cx.class_of(t)?;
        // Among the object type defs only: a scan of every def made this cost grow with the
        // program's functions at each call. The order is the sort's below.
        let adts = self.cx.classes_asked(Question::Subclasses(d));
        let mut subs: Vec<(usize, DefId)> = (adts.iter().copied())
            .filter(|&s| {
                s != d
                    && self.cx.adt(s).is_some_and(|a| a.kind == AdtKind::Class)
                    && self.cx.class_extends(s, d)
            })
            .map(|s| (self.class_depth(s), s))
            .collect();
        subs.sort_by(|a, b| b.0.cmp(&a.0).then(a.1 .0.cmp(&b.1 .0)));
        (!subs.is_empty()).then(|| subs.into_iter().map(|(_, s)| s).collect())
    }

    /// The classes whose instances an interface value of `iface` (type `t`) can hold, deepest
    /// first; `None` (reported at `span`) when a type that is not a class implements it, whose
    /// values carry no class to tell them apart.
    pub(super) fn iface_classes(
        &mut self,
        iface: DefId,
        t: TyId,
        span: Span,
    ) -> Option<Vec<DefId>> {
        let mut classes = vec![];
        for d in self.cx.types_asked(Question::Implementers(iface)) {
            let Some(a) = self.cx.adt(d) else { continue };
            if self.cx.scopes[a.module].is_std {
                continue;
            }
            let (kind, name) = (a.kind, a.name.clone());
            if kind == AdtKind::Class {
                if self.holds_class(d, iface) {
                    classes.push((self.class_depth(d), d));
                }
                continue;
            }
            // An `any` may hold anything (`Object.keys` of one is `Intrinsic::AnyKeys`).
            if self.cx.any.is_some_and(|a| a.any == iface) {
                continue;
            }
            if self.implements(d, iface) {
                let tn = self.cx.display(t);
                self.cx.err(
                    format!("`Object.keys` cannot list the keys of a `{tn}`: `{name}` implements it and is not a class, so its values cannot be told apart at run time"),
                    span,
                );
                return None;
            }
        }
        classes.sort_by(|a, b| b.0.cmp(&a.0).then(a.1 .0.cmp(&b.1 .0)));
        Some(classes.into_iter().map(|(_, d)| d).collect())
    }

    /// May an interface value of `iface` hold an instance of class `d`: does `d`, a base class
    /// of it or one of its subclasses implement `iface`?
    pub(super) fn holds_class(&mut self, d: DefId, iface: DefId) -> bool {
        if self.class_tree_implements(d, iface) {
            return true;
        }
        let mut cur = self.cx.adt(d).and_then(|a| a.base);
        while let Some((b, _)) = cur.and_then(|t| self.cx.class_of(t)) {
            if self.implements(b, iface) {
                return true;
            }
            cur = self.cx.adt(b).and_then(|a| a.base);
        }
        false
    }

    /// Does type definition `d` (over its own type parameters) implement `iface`?
    pub(super) fn implements(&mut self, d: DefId, iface: DefId) -> bool {
        let n = self.cx.adt(d).map_or(0, |a| a.generics.len());
        let params: Vec<TyId> = (0..n as u32).map(|i| self.cx.ty.param(i)).collect();
        let t = self.cx.ty.intern(TyKind::Adt(d, params));
        self.cx.find_impl(t, iface).is_some()
    }

    /// The number of base classes of class `d`.
    pub(super) fn class_depth(&self, d: DefId) -> usize {
        let mut cur = self.cx.adt(d).and_then(|a| a.base);
        let mut n = 0;
        while let Some((b, _)) = cur.and_then(|t| self.cx.class_of(t)) {
            n += 1;
            cur = self.cx.adt(b).and_then(|a| a.base);
        }
        n
    }

    /// The field names of the dynamic class of the object bound to `l` (static type `t`, whose
    /// own names are `keys`): `match (l) { InstanceOf(Sub) => [...], ..., _ => [...] }`.
    fn dynamic_class_keys(
        &mut self,
        l: hir::LocalId,
        t: TyId,
        keys: &[Key],
        subs: Vec<DefId>,
        span: Span,
    ) -> hir::Expr {
        let mut arms = vec![];
        for s in subs {
            let literal = self.cx.literal_structs.contains(&s);
            let names: Vec<Key> = self.cx.adt(s).map_or(vec![], |a| {
                let fields = a.fields.iter().filter(|f| !is_private_name(&f.name));
                fields
                    .filter_map(|f| listed_name(literal, &a.fields, &f.name))
                    .map(|name| Key {
                        name,
                        optional: false,
                        presence: false,
                    })
                    .collect()
            });
            arms.push(hir::Arm {
                pat: self.pat(P::InstanceOf(s), t, span),
                guard: None,
                body: self.name_array(&names, span),
            });
        }
        arms.push(hir::Arm {
            pat: self.pat(P::Wildcard, t, span),
            guard: None,
            body: self.name_array(keys, span),
        });
        let obj = self.mk(H::Local(l, hir::UseMode::Borrow), t, span);
        let str_array = self.cx.ty.array(self.cx.ty.str_);
        let kind = H::Match {
            scrutinee: Box::new(obj),
            arms,
        };
        self.mk(kind, str_array, span)
    }

    /// The keys of a value bound to `l`, testing the optional ones: `["a", ...(<keys>.b !=
    /// null ? ["b"] : [])]`, with a presence field's flag (`FieldPresent`, bound to a temporary
    /// first) instead of the null test.
    fn present_keys(
        &mut self,
        l: hir::LocalId,
        keys: &[Key],
        str_array: TyId,
        span: Span,
    ) -> hir::Expr {
        let name = format!("<keys@{}>", span.lo);
        let it = ast::Ident {
            name: name.clone(),
            span,
        };
        self.push_scope();
        if let Some(scope) = self.f.scopes.last_mut() {
            scope.names.insert(name, l);
        }
        let mut lets = vec![];
        let elems = keys
            .iter()
            .map(|k| {
                let lit = synth(ast::ExprKind::Lit(ast::Lit::Str(k.name.clone())), span);
                if !k.optional {
                    return lit;
                }
                let field = synth(
                    ast::ExprKind::Member {
                        object: Box::new(synth(ast::ExprKind::Ident(it.clone()), span)),
                        prop: ast::Ident {
                            name: k.name.clone(),
                            span,
                        },
                        optional: false,
                    },
                    span,
                );
                let present = match k.presence {
                    true => self.presence_flag(&field, &k.name, span, &mut lets),
                    false => synth(
                        ast::ExprKind::Binary {
                            op: ast::BinaryOp::NotEq,
                            lhs: Box::new(field),
                            rhs: Box::new(synth(ast::ExprKind::Lit(ast::Lit::Null), span)),
                        },
                        span,
                    ),
                };
                let cond = ast::ExprKind::Cond {
                    cond: Box::new(present),
                    then: Box::new(synth(ast::ExprKind::Array(vec![lit]), span)),
                    els: Box::new(synth(ast::ExprKind::Array(vec![]), span)),
                };
                synth(ast::ExprKind::Spread(Box::new(synth(cond, span))), span)
            })
            .collect();
        let array = synth(ast::ExprKind::Array(elems), span);
        let h = self.expr(&array, Some(str_array), Want::Move);
        self.pop_scope();
        self.with_lets(lets, h)
    }

    /// `FieldPresent(<field>)` bound to a temporary in the current scope, and the name that
    /// reads it.
    fn presence_flag(
        &mut self,
        field: &ast::Expr,
        key: &str,
        span: Span,
        lets: &mut Vec<hir::Stmt>,
    ) -> ast::Expr {
        let place = self.expr(field, None, Want::Borrow);
        let b = self.cx.ty.bool_;
        let flag = self.intrinsic(hir::Intrinsic::FieldPresent, vec![place], b, span);
        let name = format!("<present@{}:{key}>", span.lo);
        let read = self.temp(&name, flag, lets);
        if let (H::Local(local, _), Some(scope)) = (&read.kind, self.f.scopes.last_mut()) {
            scope.names.insert(name.clone(), *local);
        }
        synth(ast::ExprKind::Ident(ast::Ident { name, span }), span)
    }

    /// The keys `Object.keys` lists for a value of type `t` (its own static type's fields), or
    /// `None` (reported at `span`): `t` is not an object type, struct or class.
    pub(super) fn object_key_names(&mut self, t: TyId, span: Span) -> Option<Vec<Key>> {
        let d = match self.cx.ty.kind(t) {
            TyKind::Adt(d, _) => Some(*d),
            _ => None,
        };
        let Some(a) = d.and_then(|d| self.cx.adt(d)) else {
            return self.not_an_object(t, span);
        };
        // A std class's fields are its internals, except those of `import.meta`'s class, whose
        // fields are Node's keys of `import.meta`.
        if a.kind != AdtKind::Anon
            && self.cx.scopes[a.module].is_std
            && self.cx.modules[a.module].path != velt_common::std_module!(lang_import_meta)
        {
            return self.not_an_object(t, span);
        }
        let class = a.kind == AdtKind::Class;
        let literal = self.cx.literal_structs.contains(&d.expect("ICE: an ADT"));
        let keys = a
            .fields
            .iter()
            .filter(|f| {
                !is_private_name(&f.name) && crate::property_order::symbol_key(&f.name).is_none()
            })
            .filter_map(|f| {
                Some(Key {
                    name: listed_name(literal, &a.fields, &f.name)?,
                    optional: (f.optional && !class) || f.declared_only,
                    presence: crate::anon::has_presence(&self.cx.ty, a.kind, f),
                })
            });
        // JavaScript's order: array-index names (`"404"`) first, ascending (#756).
        let keys: Vec<Key> = keys.collect();
        let names: Vec<&str> = keys.iter().map(|k| k.name.as_str()).collect();
        let order = crate::property_order::js_key_order(&names);
        let mut keys: Vec<Option<Key>> = keys.into_iter().map(Some).collect();
        Some(order.into_iter().filter_map(|i| keys[i].take()).collect())
    }

    /// Reports that `Object.keys` cannot list the keys of a `t`.
    fn not_an_object<T>(&mut self, t: TyId, span: Span) -> Option<T> {
        let tn = self.cx.display(t);
        let mut diag = Diagnostic::error(format!("{NOT_AN_OBJECT}, found `{tn}`"), span);
        let map = self.cx.prelude_adt("Map");
        let fix = match self.cx.ty.kind(t) {
            TyKind::Adt(d, _) if Some(*d) == map => Some("list a map's keys with `m.keys()`"),
            TyKind::Adt(d, _) if self.cx.is_json_value(*d) => {
                Some("list a JSON object's keys with `v.keys()`")
            }
            TyKind::Option(..) => Some("test for `null` first"),
            _ => None,
        };
        if let Some(fix) = fix {
            diag = diag.with_note(fix);
        }
        self.cx.error(diag);
        None
    }
}

/// Is `e` an object literal (in parentheses or not)?
fn is_object_lit(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(inner) => is_object_lit(inner),
        ast::ExprKind::Object(_) => true,
        _ => false,
    }
}

/// The key field `name` of an ADT with `fields` is listed under, if any. An object literal's
/// (`literal`) accessor pair is one property: its getter's field is listed under the name, and
/// a setter's (`set k`) only when there is no getter.
fn listed_name(literal: bool, fields: &[crate::defs::FieldInfo], name: &str) -> Option<String> {
    match name.strip_prefix("set ") {
        Some(n) if literal && fields.iter().any(|f| f.name == n) => None,
        Some(n) if literal => Some(n.to_string()),
        _ => Some(name.to_string()),
    }
}

/// An ES private field (`#x`): `Object.keys` does not list it, as in JavaScript.
fn is_private_name(name: &str) -> bool {
    name.starts_with(ast::PRIVATE_NAME_PREFIX)
}

/// Can `e` be evaluated a second time to the same object without side effects (a name,
/// `this`, or a property of one)?
pub(crate) fn reevaluable(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Ident(_) | ast::ExprKind::This => true,
        ast::ExprKind::Paren(inner) => reevaluable(inner),
        ast::ExprKind::Member {
            object,
            optional: false,
            ..
        } => reevaluable(object),
        _ => false,
    }
}
