//! `switch` statements (https://veltlang.com/docs/reference/control-flow/ "switch", hir_encodings.md "switch"): JS semantics —
//! the first case whose value equals the discriminant is entered (`default` when none does),
//! bodies fall through into the next case unless they `break` / return / throw.
//!
//! Desugaring (no HIR statement of its own):
//! - The dispatch is a `Match` on the scrutinee (`cases`): case values become patterns, so
//!   union / enum tags and integers dispatch through a jump table (VIR `Switch`).
//! - When no body falls through into another non-empty body (the common case), each group
//!   of labels with its body is one arm; `default` is the last arm (`_`).
//! - Otherwise the match yields the index of the entered case into a local, and the bodies
//!   follow as `if (<case> <= i) { body_i }` (fallthrough runs the later bodies too).
//! - When some `break` targets the `switch`, all of it is wrapped in a labelled
//!   `while (true) { ...; break; }` that the `break`s leave; a `continue` crossing the
//!   `switch` names its loop's label (synthesized when it has none).
//!
//! Case bodies are checked with the scrutinee local narrowed to the members that can reach
//! them (their own case, plus the cases falling through into them).

pub(crate) mod cases;
mod exhaustive;
mod select;
mod undefined_box;

use velt_common::Span;
use velt_syntax::ast;

use self::cases::{Scrut, ScrutKind, Slot};
use self::select::Sel;
use super::narrow::Fact;
use super::readonly_arrays::TESTED;
use super::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, LocalId, PatKind as P, StmtKind as S, TyId};

/// A checked case: what it selects (`None`: `default`) and its body.
struct Case {
    sel: Option<Sel>,
    body: hir::Block,
    /// The body can complete normally (and so falls into the next case).
    falls: bool,
}

impl FnCx<'_, '_> {
    pub(crate) fn switch_stmt(
        &mut self,
        disc: &ast::Expr,
        cases: &[ast::SwitchCase],
        label: Option<&ast::Ident>,
        span: Span,
        out: &mut Vec<hir::Stmt>,
    ) {
        let caught = self.decided_by_caught(disc, "switch", disc.span);
        let disc = caught.as_ref().unwrap_or(disc);
        // `switch (path as Route)` of a `string` compares the string (#1410).
        let plain = self.switch_string_operand(disc);
        let disc = plain.as_ref().unwrap_or(disc);
        let mut stmts = vec![];
        let has_default = cases.iter().any(|c| c.test.is_none());
        // `switch (xs[i]?.k)`: a missing element goes to `default`.
        let chain = crate::body::expr::in_optional_chain(disc);
        if chain && has_default {
            self.asks_for_element(disc);
        }
        self.index_reads.switch = (cases.iter().filter_map(|c| c.test.as_ref()))
            .any(super::expr::str_index_uses::tells_missing);
        let mut s = self.scrutinee_as_is(disc, has_default, &mut stmts);
        let mut sels: Vec<(Option<Sel>, Span)> = cases
            .iter()
            .map(|c| (c.test.as_ref().map(|t| self.case_sel(&s, t)), c.span))
            .collect();
        self.undefined_box_cases(&s, cases, &mut sels);
        let mut missing = Self::uncovered(&s, &sels);
        if s.unseen.is_some_and(|k| missing == [k]) {
            missing.clear();
            s.partial = true;
        }
        let complete = has_default || (!s.slots.is_empty() && missing.is_empty());
        self.enter_loop(label, true);
        // Without `default`, the values no case takes skip the `switch` (TypeScript accepts a
        // switch that does not cover every member): after it they are what is left.
        let skipped = (!complete).then_some(missing);
        let checked = self.case_bodies(&s, disc, cases, sels, skipped);
        let lp = self.exit_loop();
        stmts.extend(self.dispatch(s, checked, complete, span));
        let stmts = match (lp.has_break, lp.hir_label()) {
            (true, Some(l)) => vec![self.run_once(stmts, l, span)],
            _ => stmts,
        };
        let block = hir::Block {
            stmts,
            value: None,
            span,
        };
        Self::push(out, S::Block(block), span);
    }

    /// Check every case body (from the narrowing state before the `switch`). Afterwards only
    /// what holds on every way out still holds: the bodies that leave the `switch` by `break`
    /// or by completing the last one, and the values no case takes (`skipped`, without
    /// `default`), which keep what holds before the `switch` narrowed to those members.
    fn case_bodies(
        &mut self,
        s: &Scrut,
        disc: &ast::Expr,
        cases: &[ast::SwitchCase],
        sels: Vec<(Option<Sel>, Span)>,
        skipped: Option<Vec<usize>>,
    ) -> Vec<Case> {
        let before = self.narrow_state();
        let covered: Vec<usize> = sels
            .iter()
            .filter_map(|(sel, _)| sel.as_ref())
            .flat_map(|sel| sel.covered.iter().copied())
            .collect();
        let mut exits = vec![];
        let mut breaks = false;
        let mut out = vec![];
        let last = cases.len().saturating_sub(1);
        let mut incoming: Option<Vec<usize>> = None;
        let name = s.local.map(|l| match self.token_global_name(l) {
            Some(n) => n.to_string(),
            None => self.f.locals[l.0 as usize].name.clone(),
        });
        // The state where the previous body fell through into this one.
        let mut fell: Option<super::locals::NarrowState> = None;
        // Where the run of cases this one shares its body with starts (`case A: case B: …`), when
        // no body falls into it.
        let mut run = Some(0);
        let mut literals = super::narrow::literal_facts::CaseLiterals::default();
        // The state at each `break` is exact unless a `finally` runs between it and the exit.
        let exact = !cases.iter().any(|c| c.body.iter().any(has_finally));
        for (i, (c, (sel, _))) in cases.iter().zip(sels).enumerate() {
            self.restore_narrowing(&before);
            // Reached from the `switch` or by falling through: what holds on both ways in
            // (`case 1: x = null;` falling into `case 2:` undoes the narrowing of `x` there).
            let through = fell.take();
            let known = literals.enter(c.test.as_ref(), through.is_some());
            if let Some(st) = &through {
                self.meet_narrowing(st);
            }
            let mut reach: Vec<usize> = match &sel {
                Some(sel) => sel.touched.clone(),
                None => (0..s.slots.len())
                    .filter(|k| !covered.contains(k))
                    .collect(),
            };
            let fell_in = incoming.take().filter(|v| !v.is_empty());
            let entered = fell_in.is_none() && through.is_none();
            reach.extend(fell_in.unwrap_or_default());
            self.push_scope_until(c.span.hi);
            let known = self.case_literal_fact(&s.expr, known);
            for f in self.slot_facts(s, &reach).into_iter().chain(known) {
                self.narrow(&f);
            }
            literals.leave(&c.body);
            if entered {
                self.typeof_case_view(s, c.test.as_ref());
            }
            if let Some(f) = self.unknown_case_fact(s, &cases[..=i], &out) {
                self.narrow(&f);
            }
            if let Some(start) = run {
                self.enum_case_facts(disc, &cases[start..=i]);
                self.chain_case_facts(disc, &cases[start..=i]);
            }
            let mut stmts = vec![];
            self.stmts_into(&c.body, &mut stmts);
            let end_facts = self.scope_end_facts();
            self.pop_scope();
            let body = hir::Block {
                stmts,
                value: None,
                span: c.span,
            };
            let falls = !crate::flow::block_diverges(&body, &self.cx.ty);
            // A body that reassigns the value falls into the next one with any member.
            let reassigns = name.as_deref().is_some_and(|n| assigns(&c.body, n))
                || self.assigns_path(s.local, &c.body);
            incoming = match (falls, reassigns) {
                (false, _) => None,
                (true, false) => Some(reach),
                (true, true) => Some((0..s.slots.len()).collect()),
            };
            // A `break` may leave before facts the rest of the body adds: only those that
            // also held before the `switch` are kept (`before` is met below).
            let breaks_here = breaks_out(&body);
            breaks |= breaks_here;
            // A body that runs to its end passes on what still holds there (its own assignments
            // win over the case's facts). Each `break` passes on the state where it is
            // (`LoopCx::break_states`), except across a `finally`, which may change it after
            // the `break`: then only what held before the `switch` and still holds at the end
            // of the breaking body is kept.
            if exact || !c.body.iter().any(has_break) {
                end_facts.iter().for_each(|f| self.narrow(f));
            }
            if (breaks_here && !exact) || (falls && i == last) {
                exits.push(self.narrow_state());
            }
            if falls {
                fell = Some(self.narrow_state());
            }
            run = match falls {
                true => run.filter(|_| c.body.is_empty()),
                false => Some(i + 1),
            };
            out.push(Case { sel, body, falls });
        }
        if let Some(skipped) = skipped {
            self.restore_narrowing(&before);
            for f in self.slot_facts(s, &skipped) {
                self.narrow(&f);
            }
            exits.push(self.narrow_state());
        }
        let break_states = match self.f.loops.last_mut() {
            Some(lp) if lp.is_switch => std::mem::take(&mut lp.break_states),
            _ => vec![],
        };
        if exact {
            exits.extend(break_states);
        } else if breaks {
            exits.push(before.clone());
        }
        // With no way out, what follows is unreachable: the state before is as good as any.
        let mut exits = exits.into_iter();
        self.restore_narrowing(&exits.next().unwrap_or(before));
        for st in exits {
            self.meet_narrowing(&st);
        }
        out
    }

    /// `case "string":` on `typeof x` with `x` a `T | string`, entered only from the `switch`:
    /// `x` reads as a `string` (`typeof_view`), as an `unknown` does after the test.
    fn typeof_case_view(&mut self, s: &Scrut, test: Option<&ast::Expr>) {
        let (ScrutKind::TypeOf, Some(l)) = (&s.kind, s.local) else {
            return;
        };
        let Some(ast::ExprKind::Lit(ast::Lit::Str(tag))) = test.map(|t| &t.kind) else {
            return;
        };
        let ty = self.local_ty(l);
        if self.cx.dynamic(ty).is_some() {
            let facts = self.dynamic_tag_facts(l, tag);
            facts.iter().for_each(|f| self.narrow(f));
            return;
        }
        let Some(vs) = self.allowed_members(l) else {
            return;
        };
        let ty = self.narrowable_ty(l);
        let u = self.cx.ty.core(ty).unwrap_or(ty);
        if let Some(f) = self.typeof_view(l, u, &vs, tag) {
            self.narrow(&f);
        }
    }

    /// `case "a":` on a variable `x` of type `unknown`, or `case "string":` on `typeof x`, the last
    /// of `cases`: in its body `x` reads as that value, or as one of the type the tag names; as one
    /// of those of the cases without a body before it, too. Nothing when one is no value of a
    /// primitive type, is `default`, or a body before (`done`) falls into it.
    fn unknown_case_fact(
        &mut self,
        s: &Scrut,
        cases: &[ast::SwitchCase],
        done: &[Case],
    ) -> Option<Fact> {
        let l = s.local?;
        if self.cx.dynamic(self.local_ty(l)) != Some(crate::any::Dynamic::Unknown) {
            return None;
        }
        let of = |f: &mut Self, c: &ast::SwitchCase| {
            let test = c.test.as_ref()?;
            match s.kind {
                ScrutKind::Plain => f.eq_value_type(test),
                ScrutKind::TypeOf => f.typeof_value_type(test),
                _ => None,
            }
        };
        let mut t = of(self, cases.last()?)?;
        for (c, before) in cases.iter().zip(done).rev() {
            if !before.falls {
                break;
            }
            if !c.body.is_empty() {
                return None;
            }
            let u = of(self, c)?;
            if t != u {
                t = self.unknown_values_join(l, t, u)?;
            }
        }
        self.mark_local(l, TESTED);
        Some(Fact::Class(l, t))
    }

    /// Narrowing of the scrutinee local in a body reached by the values of `reach` (slots).
    fn slot_facts(&mut self, s: &Scrut, reach: &[usize]) -> Vec<Fact> {
        let Some(l) = s.local else {
            return vec![];
        };
        if matches!(s.kind, ScrutKind::Enum(_)) || s.slots.is_empty() {
            return vec![];
        }
        let mut facts = vec![];
        let local_ty = self.narrowable_ty(l);
        let inner = self.cx.ty.core(local_ty).unwrap_or(local_ty);
        if inner != local_ty && reach.iter().all(|&k| s.slots[k].member.is_some()) {
            facts.push(Fact::NonNull(l));
        } else {
            // `case null:` of a `T | null | undefined`, or `case "object":` of its `typeof`.
            for nothing in [hir::Nothing::Undefined, hir::Nothing::Null] {
                let is = |x: &Slot| x.nothing == Some(nothing);
                if s.slots.iter().any(is) && !reach.iter().any(|&k| is(&s.slots[k])) {
                    facts.push(Fact::Excludes(l, nothing));
                }
            }
        }
        if self.cx.union_def(inner).is_some() {
            if self.cx.union_def(s.of).is_some() {
                let vs: Vec<u32> = (reach.iter()).filter_map(|&k| s.slots[k].variant).collect();
                let Some(vs) = self.members_in(s.of, inner, vs) else {
                    return facts;
                };
                let view = self.enum_view(l, inner, &vs);
                facts.push(Fact::Members(l, vs));
                facts.extend(view);
            } else if reach.is_empty() {
                facts.push(Fact::Members(l, vec![]));
            }
            // Otherwise flow narrowing already reduced the local to the one member its read has
            // (`const c: Sh = { kind: "pt", .. }`): the slots have no variants, and each value
            // reaching the body is that member.
        }
        facts
    }

    /// The members `vs` of union `from` as members of union `to`: a field path that a test left
    /// some members of reads as the union of those. `None` when one is none of `to`.
    fn members_in(&mut self, from: TyId, to: TyId, vs: Vec<u32>) -> Option<Vec<u32>> {
        if from == to {
            return Some(vs);
        }
        let (from, to) = (self.cx.union_members(from)?, self.cx.union_members(to)?);
        let at = |v: u32| to.iter().position(|m| *m == from[v as usize]);
        vs.into_iter().map(|v| at(v).map(|i| i as u32)).collect()
    }

    /// Does `body` assign the switched `l`, the token of a field path, or a prefix of it?
    fn assigns_path(&mut self, l: Option<LocalId>, body: &[ast::Stmt]) -> bool {
        let Some((l, root)) = l.and_then(|l| Some((l, self.token_path(l)?.0))) else {
            return false;
        };
        let name = match self.token_global_name(root) {
            Some(n) => n.to_string(),
            None => self.f.locals[root.0 as usize].name.clone(),
        };
        assigns(body, &name) || (body.iter()).any(|st| self.tokens_written_in(st).contains(&l))
    }

    /// The dispatch statements (see the module docs).
    fn dispatch(
        &mut self,
        s: Scrut,
        cases: Vec<Case>,
        exhaustive: bool,
        span: Span,
    ) -> Vec<hir::Stmt> {
        let n = cases.len();
        let simple = cases
            .iter()
            .enumerate()
            .all(|(i, c)| i + 1 == n || c.body.stmts.is_empty() || !c.falls);
        let groups = if simple { groups(&cases) } else { None };
        match groups {
            Some(g) => vec![self.match_dispatch(s, cases, g, exhaustive, span)],
            None => self.index_dispatch(s, cases, exhaustive, span),
        }
    }

    /// One arm per group of labels sharing a body; `default` last.
    fn match_dispatch(
        &mut self,
        s: Scrut,
        cases: Vec<Case>,
        groups: Vec<(usize, usize)>,
        exhaustive: bool,
        span: Span,
    ) -> hir::Stmt {
        let sty = s.expr.ty;
        let never = self.cx.ty.never;
        let mut cases: Vec<Option<Case>> = cases.into_iter().map(Some).collect();
        let mut arms = vec![];
        let mut default_arm = None;
        for (lo, hi) in groups {
            let group: Vec<Case> = (lo..=hi).filter_map(|i| cases[i].take()).collect();
            let is_default = group.iter().any(|c| c.sel.is_none());
            let body = group
                .last()
                .map(|c| c.body.clone())
                .expect("ICE: empty group");
            let body = self.block_value(body);
            let mut pats = vec![];
            let mut guard = None;
            for c in group {
                if let Some(sel) = c.sel {
                    pats.push(sel.pat);
                    guard = sel.guard.or(guard);
                }
            }
            let pat = match (is_default, pats.len()) {
                (true, _) | (false, 0) => self.pat(P::Wildcard, sty, span),
                (false, 1) => pats.pop().expect("ICE: one pattern"),
                (false, _) => self.pat(P::Or(pats), sty, span),
            };
            let arm = hir::Arm {
                pat,
                guard: guard.map(Box::new),
                body,
            };
            if is_default {
                default_arm = Some(arm);
            } else {
                arms.push(arm);
            }
        }
        match default_arm {
            Some(a) => arms.push(a),
            None if exhaustive && s.partial => arms.push(self.unreachable_case(sty, span)),
            None if exhaustive => {}
            None => arms.push(hir::Arm {
                pat: self.pat(P::Wildcard, sty, span),
                guard: None,
                body: self.unit_expr(span),
            }),
        }
        let ty = if exhaustive && arms.iter().all(|a| a.body.ty == never) {
            never
        } else {
            self.cx.ty.unit
        };
        let m = H::Match {
            scrutinee: Box::new(s.expr),
            arms,
        };
        hir::Stmt {
            kind: S::Expr(self.mk(m, ty, span)),
            span,
        }
    }

    /// `let <case> = match (x) { case_i => i, _ => default or n }; if (<case> <= i) { body_i }`.
    fn index_dispatch(
        &mut self,
        s: Scrut,
        cases: Vec<Case>,
        exhaustive: bool,
        span: Span,
    ) -> Vec<hir::Stmt> {
        let (i64_, sty) = (self.cx.ty.i64, s.expr.ty);
        let n = cases.len();
        let int = |cx: &Self, i: usize| {
            cx.mk(
                H::Lit(hir::Lit::Int(velt_common::U128::new(i as u128))),
                i64_,
                span,
            )
        };
        let default = cases.iter().position(|c| c.sel.is_none()).unwrap_or(n);
        let mut arms = vec![];
        let mut bodies = vec![];
        for (i, c) in cases.into_iter().enumerate() {
            if let Some(sel) = c.sel {
                arms.push(hir::Arm {
                    pat: sel.pat,
                    guard: sel.guard.map(Box::new),
                    body: int(self, i),
                });
            }
            bodies.push(c.body);
        }
        arms.push(hir::Arm {
            pat: self.pat(P::Wildcard, sty, span),
            guard: None,
            body: int(self, default),
        });
        let idx = self.new_local("<case>", i64_, false, span, LocalKind::Temp);
        let m = self.mk(
            H::Match {
                scrutinee: Box::new(s.expr),
                arms,
            },
            i64_,
            span,
        );
        let mut out = vec![hir::Stmt {
            kind: S::Let {
                local: idx,
                init: Some(m),
            },
            span,
        }];
        let last = bodies.len().saturating_sub(1);
        for (i, body) in bodies.into_iter().enumerate() {
            let kind = if i == last && exhaustive {
                S::Block(body)
            } else {
                let at = self.mk(H::Local(idx, hir::UseMode::Copy), i64_, span);
                let cond = self.mk(
                    H::Binary {
                        op: hir::BinOp::LtEq,
                        lhs: Box::new(at),
                        rhs: Box::new(int(self, i)),
                    },
                    self.cx.ty.bool_,
                    span,
                );
                S::If {
                    cond: Box::new(cond),
                    then: body,
                    els: None,
                }
            };
            out.push(hir::Stmt { kind, span });
        }
        out
    }

    /// `label: while (true) { stmts; break label; }` — the target of `break`s in the bodies.
    fn run_once(&mut self, mut stmts: Vec<hir::Stmt>, label: String, span: Span) -> hir::Stmt {
        stmts.push(hir::Stmt {
            kind: S::Break(Some(label.clone())),
            span,
        });
        let body = hir::Block {
            stmts,
            value: None,
            span,
        };
        let cond = self.mk(H::Lit(hir::Lit::Bool(true)), self.cx.ty.bool_, span);
        hir::Stmt {
            kind: S::While {
                label: Some(label),
                cond: Box::new(cond),
                body: Box::new(body),
                step: None,
            },
            span,
        }
    }

    /// A case body as an arm value: `void`, or `never` when it always leaves the `switch`
    /// (`return` / `throw`; `break` leaves only the arm, so the match still completes).
    fn block_value(&mut self, b: hir::Block) -> hir::Expr {
        let ty = if crate::flow::block_diverges(&b, &self.cx.ty) && !breaks_out(&b) {
            self.cx.ty.never
        } else {
            self.cx.ty.unit
        };
        let span = b.span;
        self.mk(H::Block(b), ty, span)
    }

    /// `_ => panic(...)` for members flow narrowing ruled out.
    fn unreachable_case(&mut self, ty: hir::TyId, span: Span) -> hir::Arm {
        let msg = self.str_lit("unreachable switch case", span);
        let never = self.cx.ty.never;
        hir::Arm {
            pat: self.pat(P::Wildcard, ty, span),
            guard: None,
            body: self.intrinsic(hir::Intrinsic::Panic, vec![msg], never, span),
        }
    }
}

/// Does one of `stmts` assign the local named `name`?
fn assigns(stmts: &[ast::Stmt], name: &str) -> bool {
    let mut names = super::assigned::Assigned::default();
    for st in stmts {
        super::assigned::assigned_in_stmt(st, &mut names);
    }
    names.contains_key(name)
}

/// Groups of cases sharing a body (`(first, last)` indices): empty bodies fall into the next
/// case's. `None` when a group would need an or-pattern with guards.
fn groups(cases: &[Case]) -> Option<Vec<(usize, usize)>> {
    let mut out = vec![];
    let mut lo = 0;
    for (i, c) in cases.iter().enumerate() {
        if c.body.stmts.is_empty() && i + 1 < cases.len() {
            continue;
        }
        let guards = cases[lo..=i]
            .iter()
            .filter(|c| c.sel.as_ref().is_some_and(|s| s.guard.is_some()))
            .count();
        if guards > 0 && i > lo {
            return None;
        }
        out.push((lo, i));
        lo = i + 1;
    }
    Some(out)
}

/// Does `b` contain a `break` outside nested loops (one that may leave the `switch`)? Such a
/// body completes the match arm.
fn breaks_out(b: &hir::Block) -> bool {
    b.stmts.iter().any(|s| match &s.kind {
        // A labelled `break` may leave the `switch` too (conservatively: it completes the arm).
        S::Break(_) => true,
        S::Block(inner) => breaks_out(inner),
        S::If { then, els, .. } => breaks_out(then) || els.as_deref().is_some_and(breaks_out),
        S::Try {
            body,
            catch,
            finally,
        } => {
            breaks_out(body)
                || catch.as_ref().is_some_and(|(_, c)| breaks_out(c))
                || finally.as_deref().is_some_and(breaks_out)
        }
        _ => false,
    })
}

/// Does `s` contain a `break` statement at any depth (within this function)?
fn has_break(s: &ast::Stmt) -> bool {
    use ast::StmtKind as A;
    match &s.kind {
        A::Break(_) => true,
        A::If { then, els, .. } => {
            then.stmts.iter().any(has_break) || els.as_deref().is_some_and(has_break)
        }
        A::While { body, .. }
        | A::DoWhile { body, .. }
        | A::For { body, .. }
        | A::ForOf { body, .. } => body.stmts.iter().any(has_break),
        A::Block(b) | A::Unsafe(b) => b.stmts.iter().any(has_break),
        A::Labeled { body, .. } => has_break(body),
        A::Switch { cases, .. } => cases.iter().any(|c| c.body.iter().any(has_break)),
        A::Try {
            body,
            catch,
            finally,
        } => {
            body.stmts.iter().any(has_break)
                || catch
                    .as_ref()
                    .is_some_and(|(_, b)| b.stmts.iter().any(has_break))
                || finally
                    .as_ref()
                    .is_some_and(|b| b.stmts.iter().any(has_break))
        }
        _ => false,
    }
}

/// Does `s` contain a `try` with a `finally` block at any depth (within this function)?
pub(super) fn has_finally(s: &ast::Stmt) -> bool {
    use ast::StmtKind as A;
    let any = |b: &ast::Block| b.stmts.iter().any(has_finally);
    match &s.kind {
        A::Try {
            finally: Some(_), ..
        } => true,
        A::Try { body, catch, .. } => any(body) || catch.as_ref().is_some_and(|(_, b)| any(b)),
        A::If { then, els, .. } => any(then) || els.as_deref().is_some_and(has_finally),
        A::While { body, .. }
        | A::DoWhile { body, .. }
        | A::For { body, .. }
        | A::ForOf { body, .. } => any(body),
        A::Block(b) | A::Unsafe(b) => any(b),
        A::Labeled { body, .. } => has_finally(body),
        A::Switch { cases, .. } => cases.iter().any(|c| c.body.iter().any(has_finally)),
        _ => false,
    }
}
