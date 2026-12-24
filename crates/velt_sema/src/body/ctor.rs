//! Constructor rules (TypeScript's): a derived constructor calls `super(...)` (TS2377), also
//! when no base class has a constructor. Statements that use neither `this` nor `super` may come
//! before it (`stmt` and `expr/supers` check its placement), also when the class has
//! initialized fields or parameter properties: those are set right after `super(...)` returns,
//! as in JavaScript (TypeScript 4.6+). It must run exactly once on every path: a statement of
//! the body itself, or one in each branch of an `if` / `else` (nested `if`s too), as TypeScript
//! accepts it, unless the class has parameter properties or no ancestor has a constructor and
//! some field has an initializer (those are set right after a root-level call). Every own field
//! without a default is assigned on every path.

use velt_common::Diagnostic;
use velt_syntax::ast;

use super::stmt_shapes::is_super_call;
use super::FnCx;
use crate::defs::FnInfo;
use crate::hir::{self, DefId, LocalId, TyId};

impl FnCx<'_, '_> {
    /// Sets up the `super(...)` rules before a constructor body is checked.
    pub(super) fn ctor_begin(&mut self, f: &FnInfo, decl: &ast::FnDecl) {
        if let Some(a) = f.owner.and_then(|o| self.cx.adt(o)) {
            let own: Vec<String> = a.fields[a.own_fields_start..]
                .iter()
                .filter(|fl| !fl.has_default)
                .map(|fl| fl.name.clone())
                .collect();
            let all: Vec<String> = a.fields.iter().map(|fl| fl.name.clone()).collect();
            let (first, logical) = super::ctor_first_write::first_writes(&decl.body, &own, &all);
            self.f.first_writes = first;
            self.f.logical_targets = logical;
        }
        if f.owner.is_none() || self.this_base().is_none() {
            return;
        }
        // Until `super(...)`. Without a call on every path, the missing call is reported (not
        // every use of `this`).
        let stmts = &decl.body.stmts;
        self.f.before_super = stmts.iter().any(super_on_every_path);
        let mut nested = vec![];
        for st in stmts {
            if is_super_call(st) {
                self.f.super_sites.push(st.span);
            } else if super_on_every_path(st) {
                super_sites(st, &mut nested);
            }
        }
        if nested.is_empty() {
            return;
        }
        match self.branch_super_blocker(f, decl) {
            None => self.f.super_sites.extend(nested),
            Some(why) => {
                self.cx.error(
                    Diagnostic::error(
                        "`super(...)` must be a statement of the constructor's body itself in this class, not one in each branch of an `if`",
                        nested[0],
                    )
                    .with_note(why)
                    .with_note("call `super(...)` once before the `if`, choosing its arguments with a conditional: `super(c ? a : b);`"),
                );
                self.f.super_silent.extend(nested);
                // Reported once: not every use of `this` (a parameter property's store) too.
                self.f.before_super = false;
            }
        }
    }

    /// Why `super(...)` cannot be called in branches in constructor `f`'s class, if it cannot.
    /// After a call of a base class's constructor, wherever it is, this class's initializers
    /// run (lowering's `ctor_init`); parameter properties and, when no ancestor has a
    /// constructor, the initializers are placed after a root-level call.
    fn branch_super_blocker(&mut self, f: &FnInfo, decl: &ast::FnDecl) -> Option<String> {
        let a = self.cx.adt(f.owner?)?;
        let own = &a.fields[a.own_fields_start..];
        let class = a.name.clone();
        let mut props = decl.sig.params.iter();
        if let Some(p) = props.find(|p| own.iter().any(|fl| fl.span == p.name.span)) {
            return Some(format!(
                "`{}` is a parameter property of `{class}`, assigned right after the call",
                p.name.name
            ));
        }
        let initialized = a
            .fields
            .iter()
            .find(|fl| fl.has_default)
            .map(|fl| fl.name.clone());
        match (self.base_ctor(f), initialized) {
            (None, Some(name)) => Some(format!(
                "no base class of `{class}` has a constructor, so the initializer of the field `{name}` runs right after the call"
            )),
            _ => None,
        }
    }

    /// The constructor of the base class of constructor `f`'s class, if any.
    fn base_ctor(&mut self, f: &FnInfo) -> Option<DefId> {
        let a = self.cx.adt(f.owner?)?;
        let (b, _) = self.cx.class_of(a.base?)?;
        self.cx.adt(b).and_then(|x| x.ctor)
    }

    /// Constructor rules once the body is checked: `super(...)` called in a derived class,
    /// every own field without a default assigned on every path. Records what the field
    /// initializers the constructor runs itself may throw.
    pub(super) fn check_ctor(&mut self, def: DefId, f: &FnInfo, block: &hir::Block) {
        let Some(owner) = f.owner else { return };
        let base_ctor = self.base_ctor(f);
        let a = self.cx.adt(owner).expect("ICE: ctor owner");
        let needed: Vec<(u32, String)> = a.fields[a.own_fields_start..]
            .iter()
            .enumerate()
            // A field whose type takes `undefined` (`box: Box | undefined`) holds it until it
            // is assigned, as in JavaScript: tsc requires neither an assignment nor one before a
            // read.
            .filter(|(_, fl)| !fl.has_default && !takes_undefined(&self.cx.ty, fl.ty))
            .filter(|(_, fl)| !hir::set_flags::is_flag(&fl.name))
            .map(|(i, fl)| ((a.own_fields_start + i) as u32, fl.name.clone()))
            .collect();
        let class = a.name.clone();
        let base = a.base;
        if base_ctor.is_none() {
            // No ancestor has a constructor: this one runs every field initializer itself (with
            // one, they run after `super(...)`, which accounts for them).
            let this_ty = self.this_ty();
            for s in self.class_default_throws(this_ty, None, f.name_span) {
                self.throw_src(s);
            }
        }
        if let Some(base) = base.filter(|_| !self.f.super_called) {
            self.missing_super(f, &class, base);
        }
        let assigned = self.reads_before_assignment(owner, def, base_ctor, block, &needed);
        for (idx, name) in needed {
            if !assigned.contains(&idx) {
                self.cx.error(
                    Diagnostic::error(
                        format!(
                            "field `{name}` is not initialized by the constructor of `{class}`"
                        ),
                        f.name_span,
                    )
                    .with_note(format!("assign `this.{name} = ...` on every path")),
                );
            }
        }
    }

    /// TS2565: a read of an own field without a default (`needed`) on a path where the
    /// constructor has not assigned it yet, such as through a `catch` that skipped the `try`'s
    /// assignment (#4082). The slot holds no value there, where JavaScript reads `undefined`.
    /// Returns the fields assigned on every path that leaves the constructor (its end and each
    /// `return`): a `try`'s assignments count only when its `catch` makes them too or doesn't
    /// complete.
    fn reads_before_assignment(
        &mut self,
        class: DefId,
        def: DefId,
        base_ctor: Option<DefId>,
        block: &hir::Block,
        needed: &[(u32, String)],
    ) -> Vec<u32> {
        let mut flow =
            crate::ctor_reads::ReadFlow::new(LocalId(0), needed.iter().map(|(i, _)| *i).collect());
        flow.logical = self.logical_reads();
        flow.super_ctor = base_ctor;
        let end = flow.block(block, Some(vec![]));
        // A closure made here lets `this` escape only if it captures it (#4298).
        for (d, set) in std::mem::take(&mut flow.closures) {
            if !self.cx.this_free_closures.contains(&d) {
                flow.escape(&set);
            }
        }
        // `this` escaped before these fields were assigned: every read of them is tested
        // (`ctor_reads`, `hir::Program::unset_fields`).
        if !self.cx.scopes[self.module].is_std {
            self.cx.ctor_this_calls.push(crate::ctor_reads::ThisCall {
                class,
                target: crate::ctor_reads::Target::Ctor(def),
                unassigned: std::mem::take(&mut flow.escaped),
                escapes: flow.escapes,
            });
        }
        let exits = flow.exits.take();
        for (idx, span) in flow.reported {
            let name = needed
                .iter()
                .find(|(i, _)| *i == idx)
                .map_or("", |(_, n)| n);
            self.cx.error(
                Diagnostic::error(
                    format!("field `this.{name}` is read before the constructor assigns it"),
                    span,
                )
                .with_note(format!(
                    "on a path to this read, `this.{name}` is not assigned yet (a `catch` or `finally` runs without the `try`'s assignments, a loop's without its body's), where JavaScript reads `undefined`"
                ))
                .with_note(format!(
                    "assign `this.{name}` on every path before reading it, or give the field a default"
                )),
            );
        }
        // No path leaves the constructor normally (it always throws): every field counts.
        crate::ctor_reads::meet(end, exits)
            .unwrap_or_else(|| needed.iter().map(|(i, _)| *i).collect())
    }

    /// The targets of the constructor's `this.f ??= v` / `||=`: their read of `f` is no read
    /// before its assignment, as tsc counts it (TS2565 doesn't apply). The slot holds what it
    /// gives: a class instance, `Map` or function field is tested (`ctor_logical`), any other
    /// is told by the flag beside it (`set_flags`; the first of them in the body is an
    /// assignment instead, `ctor_first_write`).
    fn logical_reads(&self) -> Vec<velt_common::Span> {
        (self.f.logical_targets.iter())
            .filter(|(_, _, and)| !and)
            .map(|(s, ..)| *s)
            .collect()
    }

    /// The logical assignments to the constructor's fields, also those in a closure it creates (its
    /// frame is an outer one there).
    fn ctor_logical_targets(&self) -> impl Iterator<Item = &(velt_common::Span, String, bool)> {
        std::iter::once(&self.f)
            .chain(self.outer.iter())
            .flat_map(|f| f.logical_targets.iter())
    }

    /// Is the target at `span` one of the constructor's `this.f ??= v` / `||=` / `&&=`?
    pub(super) fn ctor_target(&self, span: velt_common::Span) -> bool {
        self.ctor_logical_targets().any(|(s, ..)| *s == span)
    }

    /// A constructor's `this.f ??= v` / `this.f ||= v` (`ctor_first_write`): the first write of
    /// `f` is `this.f = v`; on a class instance, `Map` or function field, any other one is
    /// `if (FieldUnset(this.f)) this.f = v`, which is JavaScript's on the `undefined` such a slot
    /// holds before it is assigned (a value of these types is never `null`, `0` or `false`). A field
    /// of another type is tested by the flag beside it (`collect/set_flags.rs`), and a set one takes the
    /// operator as written.
    pub(super) fn ctor_logical(
        &mut self,
        op: Option<ast::BinaryOp>,
        target: &ast::Expr,
        value: &ast::Expr,
        as_value: bool,
        span: velt_common::Span,
    ) -> Option<(hir::Expr, bool)> {
        use crate::hir::{ExprKind as E, TyKind as T};
        let and = match op {
            Some(ast::BinaryOp::Or | ast::BinaryOp::Nullish) => false,
            Some(ast::BinaryOp::And) => true,
            _ => return None,
        };
        if self.f.logical_plain == Some(target.span) {
            return None;
        }
        if !and && self.f.first_writes.contains(&target.span) {
            return Some(self.assign_as(None, target, value, as_value, span));
        }
        let name = (self.ctor_logical_targets())
            .find(|(s, _, a)| *s == target.span && *a == and)
            .map(|(_, f, _)| f.clone())?;
        // The field's type as the target reads here (also in a closure, through its `this`).
        let mut place = self.expr(target, None, crate::body::Want::Borrow);
        let fty = place.ty;
        let slot = match self.cx.ty.kind(fty) {
            T::Adt(..) => self.cx.class_of(fty).is_some(),
            // A type parameter: tested where it is one of those (velt_vir `field_unset`).
            T::Map(..) | T::FnPtr { .. } | T::Closure(_) | T::Param(_) => true,
            T::Dyn(..) => crate::ctor_reads::dyn_slot(self.cx, fty),
            _ => false,
        };
        // A value of any other type can't say that it is unset: the flag beside the field does.
        let flagged = !slot && !and && crate::collect::set_flags::has_flag(self.cx, &place);
        if !slot && !flagged {
            return None;
        }
        if let E::Field { mode, .. } = &mut place.kind {
            *mode = hir::UseMode::Borrow;
        }
        let (bool_, unit) = (self.cx.ty.bool_, self.cx.ty.unit);
        let unset = E::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::FieldUnset),
            args: vec![place],
        };
        let cond = self.mk(unset, bool_, target.span);
        let (write, _) = self.assign_as(None, target, value, false, span);
        // A set class, `Map` or function value is truthy and not nullish: `??=` / `||=` leave
        // it, `&&=` assigns. A type parameter may be another type (velt_vir `field_unset` is
        // false there), so a set field takes the assignment as written (`0 ||= 5` assigns).
        let set = if flagged || matches!(self.cx.ty.kind(fty), T::Param(_)) {
            let diags = self.cx.diags.len();
            self.f.logical_plain = Some(target.span);
            let (h, _) = self.assign_as(op, target, value, false, span);
            self.f.logical_plain = None;
            // The value was checked once already (`write`).
            self.cx.diags.truncate(diags);
            Some(h)
        } else {
            None
        };
        let block = |stmts: Vec<hir::Expr>| hir::Block {
            stmts: stmts
                .into_iter()
                .map(|e| hir::Stmt {
                    kind: hir::StmtKind::Expr(e),
                    span,
                })
                .collect(),
            value: None,
            span,
        };
        // `??=` / `||=` assign an unset field. `&&=` skips it as a statement, as Node does (the
        // field is `undefined` there); as a value it stops with the read guard's message, since
        // the field has no `undefined` to give (the assignment's reader reads it after this).
        let stop = if and && as_value {
            let (never, str_) = (self.cx.ty.never, self.cx.ty.str_);
            let msg = format!("TypeError: this.{name} is read before the constructor assigns it");
            let msg = self.mk(E::Lit(hir::Lit::Str(msg)), str_, target.span);
            let stop = E::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::Panic),
                args: vec![msg],
            };
            vec![self.mk(stop, never, target.span)]
        } else {
            vec![]
        };
        let (then, els) = match (and, set) {
            (false, set) => (vec![write], set.into_iter().collect()),
            (true, Some(set)) => (stop, vec![set]),
            (true, None) => (stop, vec![write]),
        };
        let (then, els) = (block(then), block(els));
        let kind = E::If {
            cond: Box::new(cond),
            then: Box::new(self.mk(E::Block(then), unit, span)),
            els: Box::new(self.mk(E::Block(els), unit, span)),
        };
        Some((self.mk(kind, unit, span), false))
    }

    /// TS2377: a derived constructor without `super(...)`, also when no base class has a
    /// constructor.
    fn missing_super(&mut self, f: &FnInfo, class: &str, base: TyId) {
        let bname = self.cx.display(base);
        let params: Vec<String> = self
            .cx
            .class_of(base)
            .and_then(|(b, _)| self.cx.adt(b).and_then(|x| x.ctor))
            .map(|c| {
                self.cx
                    .fn_info(c)
                    .params
                    .iter()
                    .map(|p| p.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let fix = match params.is_empty() {
            true => "add `super();` as the first statement of the constructor".to_string(),
            false => format!(
                "add `super({});` as the first statement of the constructor, with the arguments of `{bname}`'s constructor",
                params.join(", ")
            ),
        };
        self.cx.error(
            Diagnostic::error(
                format!("the constructor of `{class}` must call `super(...)`"),
                f.name_span,
            )
            .with_note(format!(
                "`{class}` extends `{bname}`, which must be initialized before `this` is used"
            ))
            .with_note(fix),
        );
    }
}

/// Does `s` call `super(...)` exactly once on every path: the call itself, an `if` / `else`
/// each of whose branches does, or a block with one such statement?
fn super_on_every_path(s: &ast::Stmt) -> bool {
    match &s.kind {
        _ if is_super_call(s) => true,
        ast::StmtKind::If {
            then,
            els: Some(els),
            ..
        } => once_in(&then.stmts) && super_on_every_path(els),
        ast::StmtKind::Block(b) | ast::StmtKind::Unsafe(b) => once_in(&b.stmts),
        _ => false,
    }
}

fn once_in(stmts: &[ast::Stmt]) -> bool {
    stmts.iter().filter(|s| super_on_every_path(s)).count() == 1
}

/// The `super(...);` statements of `s` (which calls it on every path), appended to `out`.
fn super_sites(s: &ast::Stmt, out: &mut Vec<velt_common::Span>) {
    let branches: Vec<&[ast::Stmt]> = match &s.kind {
        _ if is_super_call(s) => return out.push(s.span),
        ast::StmtKind::If {
            then,
            els: Some(els),
            ..
        } => {
            super_sites(els, out);
            vec![&then.stmts]
        }
        ast::StmtKind::Block(b) | ast::StmtKind::Unsafe(b) => vec![&b.stmts],
        _ => return,
    };
    for st in branches.into_iter().flatten() {
        if super_on_every_path(st) {
            super_sites(st, out);
        }
    }
}

/// Is `undefined` a value of type `t` (`T | undefined`, `T | null | undefined`)?
fn takes_undefined(ty: &crate::types::Types, t: TyId) -> bool {
    use crate::hir::{Nothing, TyKind};
    matches!(
        ty.kind(t),
        TyKind::Option(_, Nothing::Undefined | Nothing::Both)
    )
}
