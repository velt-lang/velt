//! `{ ...p }` of a class instance copies every own property of the value, as JavaScript does
//! (#6860): the `private` fields, which only the types hide, and what a subclass adds where `p`
//! holds an instance of one. The copy has the type TypeScript gives it, without these: the new
//! object keeps them as the keys its type lacks (`crate::extra_keys`), where the program shows such
//! a copy (`crate::object_copies::whole_copies`), and nothing is made of them anywhere else.
//!
//! The instance is held in a variable of its own where the spread stands (`Intrinsic::WholeSource`), a
//! source of the literal's `SpreadLit::kept`. What reads its fields is
//! a method made for its class once a copy is shown ([`Ctx::whole_method`]). A generic subclass,
//! which no test of the class tells the type arguments of, adds nothing.
//!
//! An instance of a class that may be given keys, or that one extends that may (`Ctx::may_be_given_keys`),
//! is copied the same way, by a method that makes a record of all its entries: those keys with the rest.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::recheck::made_once;
use crate::body::{FnCx, Frame, LocalKind, Want};
use crate::collect::getters::getter_def;
use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo, FnKind, ThisSig};
use crate::hir::{
    self, AdtKind, Def, DefId, ExprKind as H, Intrinsic, PassMode, PatKind, TyId, TyKind,
};
use crate::hook_calls::{self as hooks, ty, HookTy};
use crate::resolve::TyEnv;

/// The name of the variable that stands for an instance whose type hides some of its keys.
const WHOLE_SOURCE: &str = "<whole source>";

/// A subclass and the fields it adds.
pub(crate) type Added = (DefId, Vec<String>);

impl FnCx<'_, '_> {
    /// The instance at `base`, which a literal spreads, in a variable of its own if its type hides
    /// some of its keys. `taken`: the keys an object rest took from it.
    pub(in crate::body::expr) fn whole_source(
        &mut self,
        base: &hir::Expr,
        taken: &[String],
        lets: &mut Vec<hir::Stmt>,
    ) -> Option<hir::Expr> {
        if self.cx.scopes[self.module].is_std {
            return None;
        }
        let (d, _) = self.cx.class_of(base.ty)?;
        if self.cx.hidden_keys_of(d).is_empty() && !self.cx.may_be_given_keys(d) {
            return None;
        }
        // Its literal's type is known once that is made ([`Self::set_whole_type`]).
        let into = self.error_expr(base.span);
        let mut args = vec![base.clone(), into];
        args.extend(taken.iter().map(|k| self.str_lit(k, base.span)));
        let whole = self.intrinsic(Intrinsic::WholeSource, args, base.ty, base.span);
        Some(self.temp(WHOLE_SOURCE, whole, lets))
    }

    /// The instances whose types hide keys, held in `lets`, are spread into a literal of type `to`.
    pub(in crate::body::expr) fn set_whole_type(&mut self, lets: &mut [hir::Stmt], to: TyId) {
        for s in lets {
            if let hir::StmtKind::Let { init: Some(e), .. } = &mut s.kind {
                if let H::Call {
                    callee: hir::Callee::Intrinsic(Intrinsic::WholeSource),
                    args,
                } = &mut e.kind
                {
                    args[1] = self.mk(H::Lit(hir::Lit::Null), to, e.span);
                }
            }
        }
    }

    /// Is `local`, a source of a spread literal's plan, an instance whose type hides some keys?
    pub(in crate::body::expr) fn is_whole_source(&self, local: u32) -> bool {
        let l = self.f.locals.get(local as usize);
        l.is_some_and(|l| l.name == WHOLE_SOURCE)
    }

    /// An object of type `to` takes the keys that objects of the types `from` have and these lack.
    pub(in crate::body::expr) fn note_kept_into(&mut self, from: &[DefId], to: TyId) {
        if !self.cx.scopes[self.module].is_std {
            self.cx.whole.kept_into(from, to);
        }
    }

    /// Notes the literal of type `to`, with the fields `names`, that spreads instances of the classes
    /// `from`, whose types hide keys. `claimed`: the fields that such a key may be the value of.
    pub(in crate::body::expr) fn note_whole_copies(
        &mut self,
        from: &[DefId],
        to: TyId,
        (names, claimed): (&[String], &[u32]),
    ) {
        for &d in from {
            let hidden = self.cx.hidden_keys_of(d);
            // A key it was given may be one of any name that the class has no field of.
            let given = self.cx.may_be_given_keys(d);
            let own: Vec<String> = (self.cx.adt(d).into_iter())
                .flat_map(|a| a.fields.iter().map(|f| f.name.clone()))
                .collect();
            let over = (claimed.iter())
                .map(|&i| &names[i as usize])
                .any(|n| hidden.contains(n) || given && !own.contains(n));
            // Inside the class, its `private` fields are the literal's too.
            if !over && !given && hidden.iter().all(|h| names.contains(h)) {
                continue;
            }
            if over {
                // Its value is converted to the field's type, which may fail.
                self.note_cast_fault();
            }
            self.cx.whole.whole_into(d, to, over);
        }
    }
}

impl Ctx<'_> {
    /// The objects of `parts` are spread, in that order, into a new one of type `into` by generic code
    /// at this instantiation: it takes the keys their types hide or lack too (`{ ...t }` and the
    /// `...rest` of a type parameter's value, velt_vir `spread_object.rs`).
    pub(crate) fn note_generic_spread(&mut self, parts: &[TyId], into: TyId) {
        let names = |cx: &mut Self, t: TyId| cx.spread_part_fields(t).unwrap_or_default();
        let fields = names(self, into);
        for (i, &part) in parts.iter().enumerate() {
            let &TyKind::Adt(d, _) = self.ty.kind(part) else {
                continue;
            };
            if self.declared_by_std(part) {
                continue;
            }
            let hidden = match self.class_of(part) {
                Some((class, _)) => self.hidden_keys_of(class),
                None => vec![],
            };
            if hidden.is_empty() {
                if self.spreads_extra_keys(d) {
                    self.whole.generic_into(d, into, (false, false));
                }
                continue;
            }
            // The fields that a hidden key may be the value of: those given one before it alone.
            let mut given = names(self, part);
            for &later in &parts[i + 1..] {
                given.extend(names(self, later).into_iter().filter(|f| !f.optional));
            }
            let over = (fields.iter())
                .any(|f| hidden.contains(&f.name) && given.iter().all(|g| g.name != f.name));
            if over || hidden.iter().any(|h| fields.iter().all(|f| f.name != *h)) {
                self.whole.generic_into(d, into, (true, over));
            }
        }
    }

    /// The keys an instance of class `d` may have that its type, or a rest of it, hides (module docs).
    pub(in crate::body) fn hidden_keys_of(&self, d: DefId) -> Vec<String> {
        let mut out = self.private_fields(d);
        out.extend((self.added_by_subclasses(d).0.into_iter()).flat_map(|a| a.1));
        out
    }

    /// The fields that subclasses of class `d` add to its instances, the most derived first, each
    /// with those its bases below `d` add before its own; and whether a subclass is left out of them
    /// (module docs).
    pub(crate) fn added_by_subclasses(&self, d: DefId) -> (Vec<Added>, bool) {
        let user = |s: DefId| {
            (self.adt(s)).filter(|a| a.kind == AdtKind::Class && !self.modules[a.module].is_std)
        };
        let Some(of) = user(d) else {
            return (vec![], false);
        };
        let mut subs: Vec<DefId> = (self.adt_defs().iter().copied())
            .filter(|&s| s != d && user(s).is_some() && self.class_extends(s, d))
            .collect();
        subs.sort_by_key(|&s| (std::cmp::Reverse(self.class_level(s)), s.0));
        let (mut out, mut open) = (vec![], false);
        for s in subs {
            let Some(a) = user(s) else { continue };
            let added: Vec<String> = (a.fields.iter())
                .filter(|f| !f.name.starts_with(ast::PRIVATE_NAME_PREFIX) && !f.declared_only)
                .filter(|f| of.fields.iter().all(|o| o.name != f.name))
                .map(|f| f.name.clone())
                .collect();
            if added.is_empty() {
                continue;
            }
            // An instance test identifies a concrete subclass in full even
            // when the class it extends takes type arguments.
            match a.generics.names.is_empty() {
                true => out.push((s, added)),
                false => open = true,
            }
        }
        (out, open)
    }

    /// The `private` fields of the instances of class `d` that a class of the program declares.
    fn private_fields(&self, d: DefId) -> Vec<String> {
        let user = |s: DefId| self.adt(s).is_some_and(|a| !self.modules[a.module].is_std);
        (self.adt(d).into_iter().flat_map(|a| &a.fields))
            .filter(|f| !f.name.starts_with(ast::PRIVATE_NAME_PREFIX))
            .filter(|f| f.private_to.is_some_and(user))
            .map(|f| f.name.clone())
            .collect()
    }

    /// How many classes class `d` extends.
    fn class_level(&self, d: DefId) -> usize {
        let base = |d: DefId| Some(self.class_of(self.adt(d)?.base?)?.0);
        std::iter::successors(base(d), |&d| base(d))
            .take(64)
            .count()
    }

    /// The method that copies every own field of an instance of class `d` into a new object, an `any`;
    /// whether an instance of just that class has one its type hides or was given, and the names of those hidden
    /// (`hir::Program::whole_copies`). `None` in a check without std's `any`.
    pub(crate) fn whole_method(&mut self, d: DefId) -> Option<(DefId, bool, Vec<String>)> {
        let private = !self.private_fields(d).is_empty() || self.gains_field(d);
        let hidden = self.hidden_keys_of(d);
        made_once(self, |cx| cx.make_whole_method(d)).map(|m| (m, private, hidden))
    }

    fn make_whole_method(&mut self, d: DefId) -> Option<DefId> {
        let ret = self.ty.intern(TyKind::Dyn(self.any?.any, vec![]));
        let a = self.adt(d)?;
        let (module, span) = (a.module, a.span);
        let (name, generics) = (format!("{}.<copy>", a.name), a.generics.clone());
        let n = generics.names.len() as u32;
        let params: Vec<TyId> = (0..n).map(|i| self.ty.param(i)).collect();
        let recv = self.ty.intern(TyKind::Adt(d, params));
        let mut info =
            crate::collect::fn_placeholder(name.clone(), span, span, module, FnKind::Method, None);
        info.this = Some(ThisSig {
            ty: recv,
            mode: PassMode::Borrow,
        });
        info.generics = generics;
        info.ret = ret;
        info.fixed_modes = true;
        info.state = BodyState::Done;
        info.owner = Some(d);
        let def = self.alloc_def(span, DefInfo::Fn(Box::new(info)));
        let frame = Frame::new(FnKind::Method, Some(ret));
        let mut g = FnCx::new(self, module, TyEnv::new(module, &[]), frame);
        g.body_def = Some(def);
        g.owner = Some(d);
        g.cx.checking.push(def);
        let this = g.new_local("this", recv, false, span, LocalKind::This);
        let value = match g.cx.may_be_given_keys(d) {
            true => g.entries_copy(this, ret, span),
            false => {
                let this = g.mk(H::Local(this, hir::UseMode::Borrow), recv, span);
                g.whole_copy(&this, d, ret, span)
            }
        };
        g.cx.checking.pop();
        let frame = std::mem::replace(&mut g.f, Frame::new(FnKind::Method, None));
        drop(g);
        let mut body = getter_def(name, n, recv, ret, value, span);
        body.body.locals = frame.locals;
        if let DefInfo::Fn(i) = &mut self.info[def.0 as usize] {
            i.local_kinds = frame.kinds;
            i.throw_srcs = frame.uncaught;
        }
        self.defs[def.0 as usize] = Some(Def::Fn(body));
        Some(def)
    }
}

impl FnCx<'_, '_> {
    /// The body of [`Ctx::whole_method`] of a class whose instances may be given keys: a record of the
    /// entries of `this`, as the `any` `any`.
    fn entries_copy(&mut self, this: hir::LocalId, any: TyId, span: Span) -> hir::Expr {
        let name = "<this>".to_string();
        self.innermost_scope().names.insert(name.clone(), this);
        let read = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Ident(ast::Ident { name, span }),
            span,
        };
        // The keys and values are read through the value's descriptor.
        self.note_dyn_members();
        let entries = hooks::any_to_record_any(ty::Any::of(read)).ast(span);
        let record = self.expr(&entries, None, Want::Move);
        self.coerce(record, any)
    }

    /// The body of [`Ctx::whole_method`] of any other, of the instance `this` of class `d`:
    /// `match (this) { InstanceOf(Q) => { …<Q's fields> }, …, _ => { …<d's> } }`.
    fn whole_copy(&mut self, this: &hir::Expr, d: DefId, ret: TyId, span: Span) -> hir::Expr {
        let mut arms = vec![];
        for (s, _) in self.cx.added_by_subclasses(d).0 {
            let t = self.cx.ty.intern(TyKind::Adt(s, vec![]));
            let own = self.mk(H::Downcast(Box::new(this.clone())), t, span);
            arms.push(hir::Arm {
                pat: self.pat(PatKind::InstanceOf(s), this.ty, span),
                guard: None,
                body: self.instance_copy(&own, arms.len() as u32, ret, span),
            });
        }
        let body = self.instance_copy(this, arms.len() as u32, ret, span);
        if arms.is_empty() {
            return body;
        }
        arms.push(hir::Arm {
            pat: self.pat(PatKind::Wildcard, this.ty, span),
            guard: None,
            body,
        });
        let kind = H::Match {
            scrutinee: Box::new(this.clone()),
            arms,
        };
        self.mk(kind, ret, span)
    }

    /// A new object with the own fields of `this`, an instance of its class itself, as an `any`: arm `n`
    /// of the method.
    fn instance_copy(&mut self, this: &hir::Expr, n: u32, any: TyId, span: Span) -> hir::Expr {
        let TyKind::Adt(d, args) = self.cx.ty.kind(this.ty).clone() else {
            return self.error_expr(span);
        };
        let of = self.cx.adt(d).map_or(vec![], |a| a.fields.clone());
        let (mut fields, mut values) = (vec![], vec![]);
        for (i, f) in of.iter().enumerate().skip(self.cx.collection_fields(d)) {
            if f.name.starts_with(ast::PRIVATE_NAME_PREFIX) || f.declared_only {
                continue;
            }
            let ty = self.cx.subst(f.ty, &args);
            values.push(self.field_read(this, i as u32, ty, false, span));
            // A field without a value is a key all the same.
            fields.push(crate::anon::ShapeField {
                name: f.name.clone(),
                ty,
                readonly: false,
                optional: false,
            });
        }
        let (def, type_args) = self.cx.anon_def_with(&fields, self.module);
        // Each literal is known by its place.
        let at = Span {
            hi: span.hi + 1 + n,
            ..span
        };
        self.note_literal_order(
            def,
            fields.len(),
            (0..fields.len() as u32).collect(),
            Some(at),
        );
        let t = self.cx.ty.intern(TyKind::Adt(def, type_args.clone()));
        let kind = H::AdtLit {
            def,
            type_args: type_args.into(),
            fields: values,
            converted: hir::Conversion::No,
            spread: None,
        };
        let object = self.mk(kind, t, at);
        // An object the copy may keep as it is (velt_vir `extra_tags.rs`).
        if !self.cx.ty.mentions_param(t) && !self.cx.whole.objects.contains(&t) {
            self.cx.whole.objects.push(t);
        }
        self.coerce(object, any)
    }
}
