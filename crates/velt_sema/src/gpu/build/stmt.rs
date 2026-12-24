//! Statements. A statement with an error is told and left out, and the next is checked, so one
//! check tells all of them.

use velt_common::{Applicability, Diagnostic, Fix, Span};

use super::shared::{is_made_update, update_of, Does};
use super::{Builder, Reported, Slot, Target, Val, R};
use crate::gpu::ir::{self, Array, BinOp, Case, Expr, Lit, Loop, Place, Stmt, StmtKind, Ty, UnOp};
use crate::hir::{self, ExprKind as H, FloatTy, PatKind, StmtKind as S, TyKind};

impl Builder<'_, '_> {
    /// The statements of `b`; an error when one of them had any.
    pub(super) fn block(&mut self, b: &hir::Block) -> R<Vec<Stmt>> {
        let (made, bad) = self.apart(|s| {
            let bad = s.stmts(b);
            Ok(bad)
        })?;
        bad.map(|()| made)
    }

    /// Adds the statements of `b` to those of now.
    fn stmts(&mut self, b: &hir::Block) -> R<()> {
        let from = self.f.out.len();
        let mut bad = Ok(());
        for s in &b.stmts {
            let done = self.stmt(s);
            bad = bad.and(done);
        }
        if let Some(v) = &b.value {
            let done = self.value_stmt(v);
            bad = bad.and(done);
        }
        self.for_init(from);
        bad
    }

    /// `let i = …; while …` alone in a block is a `for`, whose variable ends with it.
    fn for_init(&mut self, from: usize) {
        let [Stmt {
            kind: StmtKind::Let(v, Some(_)),
            ..
        }, Stmt {
            kind: StmtKind::Loop(l),
            ..
        }] = &self.f.out[from..]
        else {
            return;
        };
        if l.init.is_some() || l.step.is_empty() || !self.f.vars[v.0].mutable {
            return;
        }
        let init = self.f.out.remove(from);
        if let Some(Stmt {
            kind: StmtKind::Loop(l),
            ..
        }) = self.f.out.last_mut()
        {
            l.init = Some(init);
        }
    }

    pub(super) fn stmt(&mut self, s: &hir::Stmt) -> R<()> {
        // What sema makes itself has no place of its own.
        if s.span.hi > s.span.lo {
            self.f.at = Some(s.span);
        }
        match &s.kind {
            S::Let { local, init } => self.declare(*local, init.as_ref(), s.span),
            S::LetPat { pat, init } => self.declare_parts(pat, init),
            S::Expr(e) => self.value_stmt(e),
            S::Return(_) if self.f.targets.iter().any(|t| t.split) => {
                Err(self.leaves_split("return", s.span))
            }
            S::Return(Some(e)) if self.f.colors => {
                self.f.returns += 1;
                self.return_color(e)
            }
            S::Return(e) => {
                let e = match e {
                    Some(e) => Some(self.expr(e)?.e),
                    None => None,
                };
                self.f.returns += 1;
                self.emit(StmtKind::Return(e));
                Ok(())
            }
            S::If { cond, then, els } => {
                let cond = self.expr(cond);
                let at = self.f.at;
                let then = self.block(then);
                let els = match els {
                    Some(b) => self.block(b),
                    None => Ok(vec![]),
                };
                self.f.at = at;
                self.emit(StmtKind::If(cond?.e, then?, els?));
                Ok(())
            }
            S::While {
                label,
                cond,
                body,
                step,
            } => match (label, body.stmts.split_last()) {
                (Some(l), Some((last, dispatch)))
                    if step.is_none() && is_switch(l, last, dispatch, &self.f.locals) =>
                {
                    self.labelled_switch(l, dispatch)
                }
                _ => self.while_loop(label.clone(), cond, body, step.as_ref()),
            },
            S::ForOf {
                label,
                binding,
                iter,
                body,
                ..
            } => self.for_of(label.clone(), binding, iter, body, s.span),
            S::Try { .. } => Err(self.refuse_with("uses `try`", s.span, |d| {
                d.with_note("nothing there throws")
            })),
            S::Break(l) => {
                let Some(k) = self.target(l.as_deref(), false) else {
                    return Err(self.outer("leaves", s.span));
                };
                if self.f.targets[k].split {
                    return Err(self.leaves_split("break", s.span));
                }
                self.f.targets[k].broken = true;
                self.emit(StmtKind::Break);
                Ok(())
            }
            S::Continue(l) if self.ends_run(l.as_deref()) => {
                self.f.returns += 1;
                self.emit(StmtKind::Return(None));
                Ok(())
            }
            S::Continue(l) => {
                if self.target(l.as_deref(), true).is_none() {
                    return Err(self.outer("goes on with", s.span));
                }
                self.emit(StmtKind::Continue);
                Ok(())
            }
            S::Block(b) => {
                self.note_count(s);
                self.stmts(b)
            }
        }
    }

    /// What a `break` (or `continue`) to `label` leaves, when it is the innermost it may leave.
    fn target(&self, label: Option<&str>, is_continue: bool) -> Option<usize> {
        let k = (self.f.targets.iter()).rposition(|t| t.is_loop || !is_continue)?;
        let named = |l: &str| self.f.targets[k].label.as_deref() == Some(l);
        label.is_none_or(named).then_some(k)
    }

    /// Does `continue` (to `label`) go on with the next run?
    fn ends_run(&self, label: Option<&str>) -> bool {
        let mut loops = self.f.targets.iter().rev().filter(|t| t.is_loop);
        let to = match label {
            Some(l) => loops.find(|t| t.label.as_deref() == Some(l)),
            None => loops.next(),
        };
        to.is_some_and(|t| t.split)
    }

    fn outer(&mut self, does: &str, span: Span) -> Reported {
        let does = format!("{does} an outer loop from an inner one or a `switch`");
        self.refuse_with(&does, span, |d| {
            d.with_note(
                "set a variable the outer loop looks at, or put the inner loop in a function",
            )
        })
    }

    fn declare(&mut self, l: hir::LocalId, init: Option<&hir::Expr>, span: Span) -> R<()> {
        let local = self.f.locals[l.0 as usize].clone();
        self.f.slots.insert(l, Slot::Bad);
        if local.name == "<case>" {
            return Err(
                self.refuse_with("has a `case` that runs on into the next", span, |d| {
                    d.with_note("end each `case` that has statements with `break` or `return`")
                }),
            );
        }
        // Its array, held while an index that calls something is evaluated.
        if let ("<object>", Some(e), true) = (local.name.as_str(), init, self.is_array(local.ty)) {
            let array = self.array(e)?;
            self.f.slots.insert(l, Slot::Array(array));
            return Ok(());
        }
        // An index evaluated once for a place that is read and written: `ns[f(k)] <<= 1`.
        if let ("<index>", Some(e)) = (local.name.as_str(), init) {
            let i = self.index_value(e)?;
            let v = self.var("", i.ty, false, i.known);
            self.is_line(v, &i.e);
            self.emit(StmtKind::Let(v, Some(i.e)));
            self.f.slots.insert(l, Slot::Var(v));
            return Ok(());
        }
        if init.is_some_and(|e| self.declare_count(l, e) || self.declare_place(l, e)) {
            return Ok(());
        }
        if let (Some(H::ArrayLit(xs)), true) = (init.map(|e| &e.kind), self.is_array(local.ty)) {
            return self.declare_array(l, &local, xs, span);
        }
        let ty = match self.plain_ty(local.ty) {
            Some(ty) => ty,
            None => return Err(self.other_variable(&local, init)),
        };
        let init = match init {
            Some(e) => Some(self.expr(e)?),
            None => None,
        };
        let mutable = local.mutable || init.is_none();
        let init = match init {
            Some(v) if !mutable && self.is_held(&local.name, &v) => {
                self.f.held.insert(l, v);
                return Ok(());
            }
            init => init,
        };
        let known = init.as_ref().and_then(|v| v.known);
        let v = self.var(&local.name, ty, mutable, known);
        if let Some(e) = init.as_ref().filter(|_| !mutable) {
            self.is_line(v, &e.e);
        }
        self.emit(StmtKind::Let(v, init.map(|v| v.e)));
        self.f.slots.insert(l, Slot::Var(v));
        Ok(())
    }

    /// A variable of a type the graphics card lacks.
    fn other_variable(&mut self, local: &hir::LocalDef, init: Option<&hir::Expr>) -> Reported {
        let t = self.sub(local.ty);
        let made_up = local.name.starts_with(['<', '#']);
        match (self.cx.ty.kind(t), init) {
            (TyKind::Error, _) => Reported,
            _ if self.handle(t).is_some() => self.no_parameter(init.map_or(local.span, |i| i.span)),
            (TyKind::Float(FloatTy::F64), Some(i)) if self.uses_wide_run(i) => self.refuse_value(i),
            (TyKind::Float(FloatTy::F64), Some(i)) if !made_up && self.gives_number(i) => {
                self.refuse_value(i)
            }
            (TyKind::Float(FloatTy::F64), init) if !made_up => {
                let name = &local.name;
                let word = if local.mutable { "let" } else { "const" };
                let does = format!("has a `number` in `{name}`, which is an `f64`");
                // Without a type of its own: `const k = 0.5`.
                let gap = init.map_or(0, |i| i.span.lo.saturating_sub(local.span.hi));
                let value = init.and_then(|i| self.value(i));
                // A whole number may be meant as a count or an index.
                let whole = value.is_some_and(|v| v.whole().is_some());
                let note = match whole {
                    true => format!("write `{word} {name}: u32 = …`, or `i32` or `f32`"),
                    false => format!("write `{word} {name}: f32 = …`"),
                };
                let fix = (gap == 3 && value.is_some() && !whole).then(|| {
                    let at = Span::new(local.span.file, local.span.hi, local.span.hi);
                    let title = format!("make `{name}` an `f32`");
                    Fix::replace(title, at, ": f32", Applicability::Review)
                });
                self.refuse_with(&does, local.span, |d| {
                    let d = d.with_note(note);
                    match fix {
                        Some(f) => d.with_fix(f),
                        None => d,
                    }
                })
            }
            // `const next = { ...p, x: 1 }`, which would be a struct with its type written.
            (_, Some(init)) if !made_up && self.cx.struct_like(t).is_some() => {
                let ty = self.cx.struct_like(t).unwrap_or_default();
                let word = if local.mutable { "let" } else { "const" };
                let note = format!("write `{word} {}: {ty} = …`", local.name);
                self.refuse_with("makes an object without a type", init.span, |d| {
                    d.with_note(note)
                })
            }
            // What makes it says more than its type.
            (_, Some(init)) if !matches!(init.kind, H::Local(..) | H::Global(_)) => {
                self.refuse_value(init)
            }
            _ => {
                let what = self.type_text(t).replacen("is ", "", 1);
                let what = what.replacen("of type", "a value of type", 1);
                self.refuse(&format!("keeps {what} in a variable"), local.span)
            }
        }
    }

    /// `let [a, b] = [x, y]`: a variable for each, all values evaluated first.
    fn declare_parts(&mut self, pat: &hir::Pat, init: &hir::Expr) -> R<()> {
        self.bad_names(pat);
        if let PatKind::Adt { fields } = &pat.kind {
            return self.declare_fields(fields, init);
        }
        let (PatKind::Tuple(pats), H::Tuple(inits)) = (&pat.kind, &init.kind) else {
            return Err(self.refuse_value(init));
        };
        let vals = self.values(inits.iter())?;
        for (p, v) in pats.iter().zip(vals) {
            match p.kind {
                PatKind::Binding(l, _) => {
                    let local = self.f.locals[l.0 as usize].clone();
                    let var = self.var(&local.name, v.ty, local.mutable, v.known);
                    self.emit(StmtKind::Let(var, Some(v.e)));
                    self.f.slots.insert(l, Slot::Var(var));
                }
                PatKind::Wildcard => {}
                _ => return Err(self.refuse("takes a tuple apart", p.span)),
            }
        }
        Ok(())
    }

    /// An expression for what it does.
    fn value_stmt(&mut self, e: &hir::Expr) -> R<()> {
        match &e.kind {
            H::Lit(hir::Lit::Unit) => Ok(()),
            H::Assign { place: to, value } => {
                let mut place = self.place(to)?;
                let access = self.f.touched.accesses.len().wrapping_sub(1);
                let at = self.f.out.len();
                let v = self.expr(value)?;
                if self.f.out.len() > at {
                    self.keep_index(&mut place, at);
                }
                let made = match is_made_update(to, value) && self.f.out.len() == at {
                    true => update_of(&place, &v.e),
                    false => None,
                };
                if let Some((op, by)) = made {
                    if matches!(place, Place::Elem(..)) {
                        self.touch_made_update(access, op);
                    }
                    self.emit(StmtKind::Assign(place, Some(op), by));
                    return Ok(());
                }
                let e = self.stored(&place, v);
                self.emit(StmtKind::Assign(place, None, e));
                Ok(())
            }
            H::CompoundAssign { op, place, value } => self.compound(*op, place, value, e.span),
            H::Block(b) => self.stmts(b),
            H::Match { scrutinee, arms } => {
                self.f.targets.push(Target {
                    label: None,
                    is_loop: false,
                    broken: false,
                    split: false,
                });
                let done = self.switch(scrutinee, arms);
                self.f.targets.pop();
                done
            }
            H::If { cond, then, els } => {
                let cond = self.expr(cond)?;
                let (then, ()) = self.apart(|s| s.value_stmt(then))?;
                let (els, ()) = self.apart(|s| s.value_stmt(els))?;
                self.emit(StmtKind::If(cond.e, then, els));
                Ok(())
            }
            H::Call { callee, args } => self.call_stmt(callee, args, e),
            // Its value is dropped, and evaluating it has no effect but what is emitted.
            _ => self.expr(e).map(|_| ()),
        }
    }

    fn place(&mut self, p: &hir::Expr) -> R<Place> {
        match &p.kind {
            H::Local(l, _) => match self.f.slots.get(l) {
                Some(Slot::Var(v)) => {
                    let v = *v;
                    self.assigned_in_run(v, p.span)?;
                    Ok(Place::Var(v))
                }
                Some(Slot::Array(Array::Local(v))) => {
                    let v = *v;
                    Err(self.own_array_used(v, "gives", " another value", p.span))
                }
                Some(Slot::Bad) => Err(Reported),
                _ => Err(self.refuse_value(p)),
            },
            H::Index { base, index, .. } => {
                let array = self.array(base)?;
                let index = self.index(array, index)?;
                let b = match array {
                    Array::Buffer(b) => b,
                    Array::Local(v) => {
                        self.assigned_in_run(v, p.span)?;
                        return Ok(Place::Item(v, index.e));
                    }
                    Array::Const(_) => return Err(self.refuse("writes to a constant", p.span)),
                };
                self.f.writes = true;
                self.touch(array, &index.e, Does::Write, p.span);
                Ok(Place::Elem(b, index.e))
            }
            H::Global(d) => {
                self.constant(*d, p.span)?;
                Err(self.refuse("writes to a constant", p.span))
            }
            // Told by the check of types: the fields of a struct are readonly.
            H::Field { base, .. } if self.cx.declared_struct(base.ty) => Err(Reported),
            _ => Err(self.refuse_value(p)),
        }
    }

    /// Keeps the index of `place` as it is before statement `at`; gives the place after it.
    fn keep_index(&mut self, place: &mut Place, at: usize) -> usize {
        match place {
            Place::Elem(_, i) | Place::Item(_, i) if !self.stays(i) => {
                let mut kept = Val {
                    ty: self.expr_ty(i),
                    e: i.clone(),
                    known: None,
                };
                let at = self.keep(&mut kept, at);
                *i = kept.e;
                at
            }
            _ => at,
        }
    }

    fn compound(
        &mut self,
        op: hir::BinOp,
        place: &hir::Expr,
        value: &hir::Expr,
        span: Span,
    ) -> R<()> {
        let mut place = self.place(place)?;
        let access = self.f.touched.accesses.len().wrapping_sub(1);
        // The index is written twice where the operator has no form with `=`.
        if matches!(&place, Place::Elem(_, i) | Place::Item(_, i) if i.has_call()) {
            let at = self.f.out.len();
            self.keep_index(&mut place, at);
        }
        let after = self.f.out.len();
        let v = self.expr(value)?;
        let read = |s: &Self, place: &Place| {
            let e = place.read();
            let ty = s.expr_ty(&e);
            Val {
                ty,
                e: match place {
                    Place::Elem(..) => s.element(ty, e),
                    Place::Var(_) | Place::Item(..) => e,
                },
                known: None,
            }
        };
        let mut old = read(self, &place);
        if self.f.out.len() > after {
            // JavaScript reads the old value before it evaluates the other.
            let at = self.keep_index(&mut place, after);
            old = read(self, &place);
            if !self.unwritten(&place, at) {
                self.keep(&mut old, at);
            }
        }
        let before = old.e.clone();
        let new = self.binary(op, old, v, span)?;
        let kind = match new.e {
            Expr::Binary(op, a, b) if *a == before && before == place.read() && !op.compares() => {
                if matches!(place, Place::Elem(..)) {
                    self.touch_update(access, op);
                }
                StmtKind::Assign(place, Some(op), *b)
            }
            e => {
                let e = self.stored(&place, Val { e, ..new });
                StmtKind::Assign(place, None, e)
            }
        };
        self.emit(kind);
        Ok(())
    }

    fn while_loop(
        &mut self,
        label: Option<String>,
        cond: &hir::Expr,
        body: &hir::Block,
        step: Option<&hir::Expr>,
    ) -> R<()> {
        let at = self.f.at;
        let returns = self.f.returns;
        let cond_span = cond.span;
        let cond = self.apart(|s| s.expr(cond));
        self.f.targets.push(Target {
            label,
            is_loop: true,
            broken: false,
            split: false,
        });
        let count = self.counting(step);
        if let Some((v, c)) = count {
            self.bound(v, c.most);
        }
        let body = self.block(body);
        if let Some((v, _)) = count {
            self.bound(v, None);
        }
        let step = match step {
            Some(_) if count.is_some_and(|(_, c)| c.wide) => {
                let (v, _) = count.expect("ICE: it counts");
                self.f.at = at;
                self.apart(|s| s.count_on(v)).map(|(made, ())| made)
            }
            Some(e) => {
                self.f.at = Some(e.span).filter(|s| s.hi > s.lo).or(at);
                self.apart(|s| s.value_stmt(e)).map(|(made, ())| made)
            }
            None => Ok(vec![]),
        };
        let target = self.f.targets.pop();
        self.f.at = at;
        let ((before, cond), body, mut step) = (cond?, body?, step?);
        let mut again = None;
        if let Some(StmtKind::If(c, then, els)) = step.last().map(|s| &s.kind) {
            if els.is_empty() && matches!(&then[..], [s] if matches!(s.kind, StmtKind::Break)) {
                again = Some(not(c.clone()));
                step.pop();
            }
        }
        let cond = Some(cond.e).filter(|c| *c != Expr::Lit(Lit::Bool(true)));
        let ends = target.is_some_and(|t| t.broken) || self.f.returns > returns;
        if cond.is_none() && !ends {
            let span = at.unwrap_or(cond_span);
            return Err(self.refuse("has a loop without an end", span));
        }
        self.emit(StmtKind::Loop(Box::new(Loop {
            init: None,
            before,
            cond,
            body,
            step,
            again,
        })));
        Ok(())
    }

    /// `for (const x of xs)`: a loop over the indices.
    fn for_of(
        &mut self,
        label: Option<String>,
        binding: &hir::Pat,
        iter: &hir::Expr,
        body: &hir::Block,
        span: Span,
    ) -> R<()> {
        let array = self.array(iter)?;
        let PatKind::Binding(l, _) = binding.kind else {
            return Err(self.refuse("takes an element apart", binding.span));
        };
        let len = match array {
            Array::Buffer(b) => Expr::Len(b),
            Array::Const(c) => Expr::Lit(Lit::U32(self.program.consts[c.0].values.len() as u32)),
            Array::Local(v) => Expr::Lit(Lit::U32(self.f.vars[v.0].len.unwrap_or(0))),
        };
        let k = self.var("k", Ty::U32, true, None);
        let at_stmt = |kind| Stmt { kind, span };
        let local = self.f.locals[l.0 as usize].clone();
        let ty = self.ty(local.ty, "goes over elements, each of which", binding.span)?;
        let x = self.var(&local.name, ty, local.mutable, None);
        self.f.slots.insert(l, Slot::Var(x));
        let elem = self.element(ty, Expr::Elem(array, Box::new(Expr::Var(k))));
        self.touch(array, &Expr::Var(k), Does::Read, iter.span);
        self.f.targets.push(Target {
            label,
            is_loop: true,
            broken: false,
            split: false,
        });
        let made = self.block(body);
        self.f.targets.pop();
        self.f.at = Some(span);
        let mut body = vec![at_stmt(StmtKind::Let(x, Some(elem)))];
        body.extend(made?);
        let one = Expr::Lit(Lit::U32(1));
        self.emit(StmtKind::Loop(Box::new(Loop {
            init: Some(at_stmt(StmtKind::Let(k, Some(Expr::Lit(Lit::U32(0)))))),
            before: vec![],
            cond: Some(Expr::Binary(
                BinOp::Lt,
                Box::new(Expr::Var(k)),
                Box::new(len),
            )),
            body,
            step: vec![at_stmt(StmtKind::Assign(
                Place::Var(k),
                Some(BinOp::Add),
                one,
            ))],
            again: None,
        })));
        Ok(())
    }

    /// `while (true) { dispatch; break l; }`, what sema makes of a `switch` with a `break`.
    fn labelled_switch(&mut self, label: &str, dispatch: &[hir::Stmt]) -> R<()> {
        self.f.targets.push(Target {
            label: Some(label.to_string()),
            is_loop: false,
            broken: false,
            split: false,
        });
        let mut done = Ok(());
        for s in dispatch {
            done = match &s.kind {
                S::Expr(hir::Expr {
                    kind: H::Match { scrutinee, arms },
                    ..
                }) => self.switch(scrutinee, arms),
                _ => self.stmt(s),
            };
            // After a `case` that runs on the rest is made up.
            if done.is_err() {
                break;
            }
        }
        self.f.targets.pop();
        done
    }

    fn switch(&mut self, on: &hir::Expr, arms: &[hir::Arm]) -> R<()> {
        let at = self.f.at;
        let x = match self.plain_ty(on.ty) {
            Some(t) if t.is_int() => self.expr(on)?,
            _ => {
                let does = "has a `switch` over something other than an `i32` or `u32`";
                return Err(self.refuse(does, on.span));
            }
        };
        let mut cases: Vec<Case> = vec![];
        let mut other = None;
        let mut seen: Vec<Lit> = vec![];
        for arm in arms {
            let mut values = vec![];
            let is_default = self.case_values(&arm.pat, arm.guard.as_ref(), x.ty, &mut values)?;
            let (body, ()) = self.apart(|s| s.value_stmt(&arm.body))?;
            // The first `case` of a value takes it.
            values.retain(|v| !seen.contains(v));
            seen.extend(values.iter().copied());
            match is_default {
                true => other = Some(body),
                false if values.is_empty() => {}
                false => cases.push(Case {
                    values,
                    body,
                    span: arm.pat.span,
                }),
            }
        }
        self.f.at = at;
        self.emit(StmtKind::Switch(x.e, cases, other.unwrap_or_default()));
        Ok(())
    }

    /// Adds the values of `pat` to `out`; true for the pattern of every value.
    fn case_values(
        &mut self,
        pat: &hir::Pat,
        guard: Option<&hir::Expr>,
        ty: Ty,
        out: &mut Vec<Lit>,
    ) -> R<bool> {
        match (&pat.kind, guard) {
            (PatKind::Wildcard, None) => Ok(true),
            (PatKind::Lit(hir::Lit::Int(n)), None) => {
                let n = *n as i128;
                out.push(match ty {
                    Ty::I32 => Lit::I32(n as i32),
                    _ => Lit::U32(n as u32),
                });
                Ok(false)
            }
            (PatKind::Or(pats), None) => {
                let mut all = false;
                for p in pats {
                    all |= self.case_values(p, None, ty, out)?;
                }
                Ok(all)
            }
            // `case LIMIT:` compares.
            (
                PatKind::Binding(..),
                Some(hir::Expr {
                    kind:
                        H::Binary {
                            op: hir::BinOp::Eq,
                            rhs,
                            ..
                        },
                    ..
                }),
            ) => match self.value(rhs).and_then(|v| v.to(ty)) {
                Some(l) => {
                    out.push(l);
                    Ok(false)
                }
                None => Err(self.not_a_case(rhs.span)),
            },
            _ => Err(self.not_a_case(pat.span)),
        }
    }

    fn not_a_case(&mut self, span: Span) -> Reported {
        let d = Diagnostic::error("a `case` on the graphics card is a constant number", span);
        self.tell(d)
    }
}

/// Is `while (true) { dispatch; last }` with `label` what sema makes of a `switch` (hir_encodings.md
/// "switch")?
pub(super) fn is_switch(
    label: &str,
    last: &hir::Stmt,
    dispatch: &[hir::Stmt],
    locals: &[hir::LocalDef],
) -> bool {
    let of = |s: &hir::Stmt| match &s.kind {
        S::Expr(e) => matches!(e.kind, H::Match { .. }),
        S::Let { local, .. } => locals[local.0 as usize].name == "<case>",
        _ => false,
    };
    matches!(&last.kind, S::Break(Some(l)) if l == label) && dispatch.iter().any(of)
}

/// `!e`.
fn not(e: ir::Expr) -> ir::Expr {
    match e {
        Expr::Unary(UnOp::Not, x) => *x,
        e => Expr::Unary(UnOp::Not, Box::new(e)),
    }
}
