//! A marked function with an ordinary loop, `for (let i = 0; i < ys.length; i++) { ys[i] = … }`,
//! and no `@index`: the graphics card runs the loop's body once for each `i`, in no order. The loop
//! variable becomes the function's last parameter, the number of the run, and `continue` ends one.
//!
//! It means what the loop means only where nobody can tell in which order the turns ran. What shows
//! it is an error: a variable from outside the loop that is changed in it, `break` and `return`, and
//! anything after the loop, all told here; and elements that aren't the run's own ([`super::own`]).

use velt_common::{Diagnostic, Span};

use super::expr::keeps_whole;
use super::sign::Sign;
use super::{Builder, Reported, Slot, Target, Val, R};
use crate::ctx::Ctx;
use crate::gpu::ir::{Expr, Stmt, StmtKind, Ty, VarId};
use crate::hir::{self, ExprKind as H, LocalId, StmtKind as S, TyKind};

/// The loop that is split, while the function is checked.
#[derive(Clone, Debug)]
pub(super) struct Split {
    /// The number of the run, a parameter.
    pub run: VarId,
    /// The loop variable of the program and, when it is an `i32`, the variable made of the run.
    pub local: LocalId,
    pub var: VarId,
    /// Of a type no graphics card has: `let i = 0`.
    pub wide: bool,
    /// The variables before this one are declared outside the loop.
    pub outside: usize,
    pub name: String,
    /// The parameter that gives the number of runs.
    pub count: u32,
    /// The loop around it, over the rows of a texture's pixels ([`super::pixels`]).
    pub row: Option<Row>,
    /// The one around that, over the layers of an array of textures.
    pub layer: Option<Row>,
}

impl Split {
    /// The loops around it.
    fn around(&self) -> impl Iterator<Item = &Row> {
        self.row.iter().chain(&self.layer)
    }
}

/// A loop over the rows or the layers, as [`Split`] has the one over the columns.
#[derive(Clone, Debug)]
pub(super) struct Row {
    pub run: VarId,
    pub local: LocalId,
    pub var: VarId,
    pub wide: bool,
    pub name: String,
}

const FORM: &str = "the loop the runs are made of is written `for (let i = 0; i < xs.length; i++)`, or with `i < n` for a parameter `n`";

/// Is `s` a loop, or a block with one?
pub(super) fn has_loop(s: &hir::Stmt, locals: &[hir::LocalDef]) -> bool {
    match &s.kind {
        S::While { label, body, .. } => match (label, body.stmts.split_last()) {
            (Some(l), Some((last, dispatch))) => !super::stmt::is_switch(l, last, dispatch, locals),
            _ => true,
        },
        S::ForOf { .. } => true,
        S::Block(b) => b.stmts.iter().any(|s| has_loop(s, locals)),
        _ => false,
    }
}

/// The parts of `for (let i = …, n = …; cond; step) body`.
pub(super) struct For<'h> {
    pub lets: &'h [hir::Stmt],
    pub label: Option<&'h String>,
    pub cond: &'h hir::Expr,
    pub body: &'h hir::Block,
    /// The variable the step adds 1 to.
    pub local: LocalId,
}

pub(super) fn for_parts<'h>(cx: &Ctx, s: &'h hir::Stmt) -> Option<For<'h>> {
    let S::Block(b) = &s.kind else {
        return None;
    };
    let (last, lets) = b.stmts.split_last()?;
    let S::While {
        label,
        cond,
        body,
        step: Some(step),
    } = &last.kind
    else {
        return None;
    };
    let local = counted(cx, step)?;
    Some(For {
        lets,
        label: label.as_ref(),
        cond,
        body,
        local,
    })
}

/// `e` without the conversions around it that keep the number of a run: `(i as u8) as u32` is
/// another number from 256 on.
pub(super) fn bare<'e>(cx: &Ctx, e: &'e hir::Expr) -> &'e hir::Expr {
    match &e.kind {
        H::Cast(x) if keeps_whole(cx, e.ty) => bare(cx, x),
        _ => e,
    }
}

fn is_number(cx: &Ctx, e: &hir::Expr, want: i128) -> bool {
    match &bare(cx, e).kind {
        H::Lit(hir::Lit::Int(n)) => n.get() as i128 == want,
        H::Lit(hir::Lit::Float(x)) => *x == want as f64,
        _ => false,
    }
}

pub(super) fn is_local(cx: &Ctx, e: &hir::Expr, l: LocalId) -> bool {
    matches!(&bare(cx, e).kind, H::Local(x, _) if *x == l)
}

/// The variable `step` adds 1 to and does nothing else.
pub(super) fn counted(cx: &Ctx, step: &hir::Expr) -> Option<LocalId> {
    let of = |place: &hir::Expr| match &place.kind {
        H::Local(l, _) => Some(*l),
        _ => None,
    };
    match &step.kind {
        H::CompoundAssign {
            op: hir::BinOp::Add,
            place,
            value,
        } if is_number(cx, value, 1) => of(place),
        H::Assign { place, value } => match &value.kind {
            H::Binary {
                op: hir::BinOp::Add,
                lhs,
                rhs,
            } if is_number(cx, rhs, 1) => of(place).filter(|l| is_local(cx, lhs, *l)),
            _ => None,
        },
        H::Block(b) => match (&b.stmts[..], &b.value) {
            ([one], None) => match &one.kind {
                S::Expr(e) => counted(cx, e),
                _ => None,
            },
            ([], Some(e)) => counted(cx, e),
            // `i++` whose value is dropped.
            ([one], Some(v)) if matches!(v.kind, H::Lit(hir::Lit::Unit)) => match &one.kind {
                S::Expr(e) => counted(cx, e),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

impl Builder<'_, '_> {
    /// Is the marked function `def` split at its loop? One that takes an `@index`, gives a value or
    /// has no array to write to isn't, and neither is a function called by a marked one.
    pub(super) fn is_split(&self, def: &hir::FnDef) -> bool {
        let [root] = &self.frames[..] else {
            return false;
        };
        !(self.cx.gpu.indices.iter()).any(|(d, _)| *d == root.def)
            && matches!(self.cx.ty.kind(def.ret), TyKind::Unit)
            && (def.params.iter().any(|p| self.is_array(p.ty)) || self.writes_texture(def))
            && (def.body.block.stmts.iter()).any(|s| has_loop(s, &def.body.locals))
    }

    /// The parameter for the number of the run, named as the loop variable.
    pub(super) fn run_param(&mut self, def: &hir::FnDef) -> VarId {
        let mut stmts = def.body.block.stmts.iter();
        let found = stmts.find(|s| has_loop(s, &def.body.locals));
        let name = match found.and_then(|s| for_parts(self.cx, s)) {
            Some(f) => def.body.locals[f.local.0 as usize].name.clone(),
            None => "i".into(),
        };
        self.var(&name, Ty::U32, false, None)
    }

    /// The body of a function that is split: what one run does.
    pub(super) fn split_body(&mut self, def: &hir::FnDef, run: VarId) -> R<Vec<Stmt>> {
        let (made, done) = self.apart(|s| {
            let mut done = Ok(());
            let mut looped = false;
            for st in &def.body.block.stmts {
                let is_loop = has_loop(st, &def.body.locals);
                let one = match (looped, is_loop) {
                    (false, true) => s.split_loop(def, st, run),
                    (false, false) => s.before_loop(st),
                    (true, true) => Err(s.refuse_with(
                        "has a second loop beside the one the runs are made of",
                        st.span,
                        |d| d.with_note("write one loop, or a `@gpu` function for each"),
                    )),
                    (true, false) => s.after_loop(st),
                };
                looped |= is_loop;
                done = done.and(one);
            }
            Ok(done)
        })?;
        done.map(|()| made)
    }

    pub(super) fn before_loop(&mut self, s: &hir::Stmt) -> R<()> {
        match &s.kind {
            S::Let { .. } | S::LetPat { .. } => self.repeated(s),
            _ => Err(
                self.refuse_with("does more than declare variables before its loop", s.span, |d| {
                    d.with_note("each run would do it again: do it in the loop, or where the function is called")
                }),
            ),
        }
    }

    /// A declaration outside the loop that is split: each run evaluates it again, so it may write to
    /// nothing, itself or in a function it calls.
    pub(super) fn repeated(&mut self, s: &hir::Stmt) -> R<()> {
        let before = std::mem::take(&mut self.f.writes);
        let done = self.stmt(s);
        let writes = std::mem::replace(&mut self.f.writes, before);
        self.f.writes |= writes;
        done?;
        if !writes {
            return Ok(());
        }
        Err(self.refuse_with("writes to an array or a texture before its loop", s.span, |d| {
            d.with_note("each run would do it again: do it in the loop, or where the function is called")
        }))
    }

    pub(super) fn after_loop(&mut self, s: &hir::Stmt) -> R<()> {
        if matches!(s.kind, S::Return(None)) {
            return Ok(());
        }
        Err(self.refuse_with("goes on after its loop", s.span, |d| {
            d.with_note("the runs are the loop's turns, and nothing comes after them: do it where the function is called")
        }))
    }

    fn other_loop(&mut self, span: Span) -> Reported {
        // `i < n` of two types that can't be compared was told, and is no comparison any more.
        let inside = |x: Span| x.file == span.file && span.lo <= x.lo && x.hi <= span.hi;
        let told =
            |d: &Diagnostic| d.is_error() && d.labels.first().is_some_and(|l| inside(l.span));
        if self.cx.diags.iter().any(told) {
            return Reported;
        }
        self.refuse_with("has a loop that can't be split into runs", span, |d| {
            d.with_note(FORM)
                .with_note("or number the runs yourself, with a parameter `@index i: u32`")
        })
    }

    fn split_loop(&mut self, def: &hir::FnDef, s: &hir::Stmt, run: VarId) -> R<()> {
        let Some(f) = for_parts(self.cx, s) else {
            return Err(self.other_loop(s.span));
        };
        let name = def.body.locals[f.local.0 as usize].name.clone();
        let mut found = None;
        for l in f.lets {
            match &l.kind {
                S::Let {
                    local,
                    init: Some(init),
                } if *local == f.local => found = Some(self.run_variable(*local, init, run)?),
                S::Let { .. } | S::LetPat { .. } => self.repeated(l)?,
                _ => return Err(self.other_loop(l.span)),
            }
        }
        let Some((var, wide)) = found else {
            return Err(self.other_loop(s.span));
        };
        self.f.split = Some(Split {
            run,
            local: f.local,
            var,
            wide,
            outside: self.f.vars.len(),
            name,
            count: 0,
            row: None,
            layer: None,
        });
        let count = self.count(def, &f)?;
        if let Some(s) = &mut self.f.split {
            s.count = count;
        }
        self.f.targets.push(Target {
            label: f.label.cloned(),
            is_loop: true,
            split: true,
            ..Target::default()
        });
        let body = self.block(f.body);
        self.f.targets.pop();
        self.f.out.extend(body?);
        Ok(())
    }

    /// Declares the loop variable: the run's number, which an `i32` is made of.
    pub(super) fn run_variable(
        &mut self,
        l: LocalId,
        init: &hir::Expr,
        run: VarId,
    ) -> R<(VarId, bool)> {
        let local = self.f.locals[l.0 as usize].clone();
        self.f.slots.insert(l, Slot::Bad);
        let is_run = keeps_whole(self.cx, local.ty);
        if is_run && self.value(init).and_then(super::constant::Value::whole) != Some(0) {
            return Err(self.refuse_with(
                "starts its loop at another number than 0",
                init.span,
                |d| d.with_note("the runs are numbered from 0: add the start where it is used"),
            ));
        }
        let t = self.sub(local.ty);
        let (var, wide) = match self.plain_ty(t) {
            Some(Ty::U32) => (run, false),
            Some(Ty::I32) => {
                let v = self.var(&local.name, Ty::I32, false, None);
                let e = Expr::Convert(Ty::I32, Box::new(Expr::Var(run)));
                self.is_line(v, &e);
                // It is below the count, an `i32`.
                self.f.signs.insert(v, Sign::NotBelow);
                self.emit(StmtKind::Let(v, Some(e)));
                (v, false)
            }
            None if keeps_whole(self.cx, t) => (run, true),
            None if matches!(self.cx.ty.kind(t), TyKind::Error) => return Err(Reported),
            _ => {
                let does = format!(
                    "counts its loop with `{}`, of type `{}`",
                    local.name,
                    self.cx.display(t)
                );
                return Err(self.refuse_with(&does, local.span, |d| {
                    d.with_note(format!(
                        "the runs are numbered with a `u32`: write `let {} = 0`",
                        local.name
                    ))
                }));
            }
        };
        self.f.slots.insert(l, Slot::Var(var));
        Ok((var, wide))
    }

    /// The parameter that gives the number of runs: `i < xs.length` or `i < n`.
    fn count(&mut self, def: &hir::FnDef, f: &For<'_>) -> R<u32> {
        let H::Binary {
            op: hir::BinOp::Lt,
            lhs,
            rhs,
        } = &f.cond.kind
        else {
            return Err(self.other_loop(f.cond.span));
        };
        if !is_local(self.cx, lhs, f.local) {
            return Err(self.other_loop(f.cond.span));
        }
        let v = match self.plain_ty(rhs.ty) {
            Some(_) => self.expr(rhs)?,
            None => match self.value(rhs) {
                Some(_) => return Err(self.other_loop(f.cond.span)),
                None => self.whole(rhs)?,
            },
        };
        let mut e = v.e;
        loop {
            e = match e {
                Expr::Len(b) => return Ok(b.param),
                // The length of an array fits an `i32`; a number that is converted may not.
                Expr::Convert(_, x) if matches!(*x, Expr::Len(_)) => *x,
                Expr::Var(v) => {
                    let run = self.f.split.as_ref().map_or(0, |s| s.run.0);
                    if v.0 < run {
                        let values = (0u32..).zip(&def.params);
                        let mut values = values.filter(|(_, p)| !self.is_bound(p.ty));
                        if let Some((k, _)) = values.nth(v.0) {
                            return Ok(k);
                        }
                    }
                    // `const n = xs.length`.
                    let init = self.f.out.iter().find_map(|s| match &s.kind {
                        StmtKind::Let(x, Some(e)) if *x == v => Some(e.clone()),
                        _ => None,
                    });
                    match init.filter(|_| !self.f.vars[v.0].mutable) {
                        Some(e) => e,
                        None => return Err(self.other_loop(f.cond.span)),
                    }
                }
                _ => return Err(self.other_loop(f.cond.span)),
            }
        }
    }

    /// The number of the run `l` is, as the variable of the loop that is split, of a type no graphics
    /// card has.
    pub(super) fn wide_run_var(&self, l: LocalId) -> Option<VarId> {
        let s = self.f.split.as_ref()?;
        let row = s.around().find(|r| r.wide && r.local == l);
        (row.map(|r| r.run)).or_else(|| (s.wide && s.local == l).then_some(s.run))
    }

    /// `i` or `i + 1` for such a variable: a whole number from 0, which a `u32` holds as well, as no
    /// array has 2^31 elements there.
    pub(super) fn wide_run(&mut self, e: &hir::Expr) -> Option<Val> {
        let of = |s: &Self, e: &hir::Expr| match &bare(s.cx, e).kind {
            H::Local(l, _) => s.wide_var(*l).filter(|_| s.is_exact(*l)).map(|v| Val {
                e: Expr::Var(v),
                ty: Ty::U32,
                known: None,
            }),
            _ => None,
        };
        let e = bare(self.cx, e);
        if let Some(v) = of(self, e) {
            return Some(v);
        }
        let H::Binary {
            op: hir::BinOp::Add,
            lhs,
            rhs,
        } = &e.kind
        else {
            return None;
        };
        let (run, by, first) = match of(self, lhs) {
            Some(run) => (run, rhs, true),
            None => (of(self, rhs)?, lhs, false),
        };
        let by = self
            .value(by)?
            .whole()
            .filter(|n| (0..1 << 31).contains(n))?;
        let by = Val {
            e: Expr::Lit(crate::gpu::ir::Lit::U32(by as u32)),
            ty: Ty::U32,
            known: None,
        };
        let (a, b) = if first { (run, by) } else { (by, run) };
        Some(Val {
            e: Expr::Binary(crate::gpu::ir::BinOp::Add, Box::new(a.e), Box::new(b.e)),
            ty: Ty::U32,
            known: None,
        })
    }

    /// An error when `v`, assigned at `span`, is declared outside the loop that is split.
    pub(super) fn assigned_in_run(&mut self, v: VarId, span: Span) -> R<()> {
        let Some(s) = self.f.split.as_ref().filter(|s| v.0 < s.outside) else {
            return Ok(());
        };
        let row = s.around().find(|r| v == r.var || v == r.run);
        if v == s.var || v == s.run || row.is_some() {
            let name = row.map_or(&s.name, |r| &r.name);
            let does = format!("changes `{name}`, which counts its runs");
            return Err(self.refuse_with(&does, span, |d| {
                d.with_note("use `continue` to leave out a turn, or another variable")
            }));
        }
        let name = self.f.vars[v.0].name.clone();
        let does = format!("changes `{name}`, declared outside its loop");
        Err(self.refuse_with(&does, span, |d| {
            d.with_note(format!(
                "the loop's turns run there at once, so none can go on with what another left in `{name}`: declare it in the loop"
            ))
        }))
    }

    pub(super) fn leaves_split(&mut self, how: &str, span: Span) -> Reported {
        let does = format!("leaves its loop with `{how}`");
        self.refuse_with(&does, span, |d| {
            d.with_note("the loop's turns run there at once, so none can keep the later ones from running; `continue` ends one turn")
        })
    }

    /// The variable of a loop, of a type no graphics card has, that `e` calculates with: `i` in
    /// `xs[i] * 2` only says which element.
    fn wide_used(&self, e: &hir::Expr) -> Option<LocalId> {
        let mut indices: Vec<Span> = vec![];
        crate::visit_ref::exprs_in(e, &mut |e| {
            if let H::Index { index, .. } = &e.kind {
                crate::visit_ref::exprs_in(index, &mut |i| indices.push(i.span));
            }
        });
        let mut used = None;
        crate::visit_ref::exprs_in(e, &mut |e| match &e.kind {
            H::Local(l, _) if used.is_none() && !indices.contains(&e.span) => {
                used = self.wide_var(*l).map(|_| *l);
            }
            _ => {}
        });
        used
    }

    pub(super) fn uses_wide_run(&self, e: &hir::Expr) -> bool {
        self.wide_used(e).is_some()
    }

    /// The error for `e`, which calculates with it: what to write instead.
    pub(super) fn wide_run_used(&mut self, e: &hir::Expr) -> Reported {
        let Some(l) = self.wide_used(e) else {
            return Reported;
        };
        let local = &self.f.locals[l.0 as usize];
        let (name, ty) = (local.name.clone(), self.cx.display(local.ty));
        let does = format!("uses `{name}` as the `{ty}` it is");
        let note = match self.f.places.contains_key(&l) {
            true => format!("write `const {name}: u32 = …`, and `: u32` where the loops' variables are declared"),
            false => format!("write `{name} as f32` or `{name} as u32` here, or `let {name}: u32 = 0` in the loop"),
        };
        self.refuse_with(&does, e.span, |d| d.with_note(note))
    }
}
