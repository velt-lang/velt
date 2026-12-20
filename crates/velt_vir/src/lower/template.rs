//! `ToString` and string concatenation chains. Sema lowers a template literal (and `a + b + c`)
//! to a left fold of `StrConcat` with `ToString` around non-string parts; here the whole tree is
//! flattened into one builder, and the filled builder is the result (same layout as `VeltStr`,
//! no `finish` call). With string parts and only scalar formatted ones, every part is evaluated
//! first (JS order; each held against the parts after it) and the builder is sized once from
//! their byte lengths: one allocation, however long a part is. When a string part is a call's
//! fresh result of 1 KiB or more that nothing else holds, its buffer becomes the builder
//! instead (grown in place, the parts before it written in front), so wrapping a page in
//! `<!DOCTYPE html>${…}` or `${…}</body>` allocates nothing. Otherwise it reserves an
//! estimate and pushes every part as soon as it is evaluated (later parts cannot change what an
//! earlier part contributed). Non-string parts are appended by the shared format glue, so `${x}`
//! is what `console.log(x)` prints, except for arrays, tuples and objects, which are written as
//! JS's `String(x)` writes them (`1,2`; an object as its class's `toString()` or
//! `[object Object]`, js_string.rs).

use velt_sema::hir::{self, Intrinsic, TyId, TyKind};

use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::sequence::{root_local, Later};
use super::{cint, ice, DropEntry, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty, STR_AGG};

const STR: Ty = Ty::Agg(STR_AGG);

/// The most fresh parts a template compares to pick the one it reuses.
const MAX_FRESH: usize = 4;

/// The shortest part whose buffer a template reuses: below it, copying the part costs less
/// than checking it.
const REUSE_MIN: u64 = 1024;

/// One flattened part of a concatenation chain.
pub(super) enum Part<'e> {
    /// Static text (a string literal).
    Text(&'e str),
    /// `ToString(e)` of a non-string value, and which conversion it is ([`Fmt`]).
    Format(&'e hir::Expr, Fmt),
    /// A string-typed expression.
    Str(&'e hir::Expr),
}

/// Which `ToString` a [`Part::Format`] is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Fmt {
    /// `ToString`.
    Plain,
    /// `TemplateToString`, which throws for a symbol.
    Template,
    /// `ConcatToString`: an object through its class's `String(x)` entry with the hint
    /// `"default"` (`valueOf()` first, hooks.rs).
    Concat,
}

impl Fmt {
    /// The conversion of intrinsic `i` (`ToString`, `TemplateToString` or `ConcatToString`).
    pub(super) fn of(i: Intrinsic) -> Fmt {
        match i {
            Intrinsic::TemplateToString => Fmt::Template,
            Intrinsic::ConcatToString => Fmt::Concat,
            _ => Fmt::Plain,
        }
    }
}

/// Is `e` a call, whose string result is usually fresh (see `fresh_parts`)?
fn is_call(e: &hir::Expr) -> bool {
    matches!(e.kind, hir::ExprKind::Call { .. })
}

/// Is `e` an `Intrinsic::HoldsDynamic` test: the condition of the text of a type parameter's
/// value (hir_encodings.md "Text of a type parameter"), a constant per instantiation?
pub(super) fn is_holds_dynamic(e: &hir::Expr) -> bool {
    matches!(
        e.kind,
        hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(
                Intrinsic::HoldsDynamic | Intrinsic::HoldsDynamicOrClass
            ),
            ..
        }
    )
}

/// Append the parts of `e` (a `StrConcat` tree or a leaf) in evaluation order. `pick` decides
/// a `HoldsDynamic` test, whose branch is the part (each instantiation has the parts it would
/// have without the test).
pub(super) fn flatten<'e>(
    e: &'e hir::Expr,
    out: &mut Vec<Part<'e>>,
    pick: &mut dyn FnMut(&hir::Expr) -> Option<bool>,
) {
    match &e.kind {
        hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(Intrinsic::StrConcat),
            args,
        } if args.len() == 2 => {
            flatten(&args[0], out, pick);
            flatten(&args[1], out, pick);
        }
        hir::ExprKind::If { cond, then, els } if is_holds_dynamic(cond) => match pick(cond) {
            Some(true) => flatten(then, out, pick),
            Some(false) => flatten(els, out, pick),
            None => out.push(Part::Str(e)),
        },
        hir::ExprKind::Call {
            callee:
                hir::Callee::Intrinsic(
                    i @ (Intrinsic::ToString
                    | Intrinsic::TemplateToString
                    | Intrinsic::ConcatToString),
                ),
            args,
        } if args.len() == 1 => out.push(Part::Format(&args[0], Fmt::of(*i))),
        hir::ExprKind::Lit(hir::Lit::Str(s)) => out.push(Part::Text(s)),
        _ => out.push(Part::Str(e)),
    }
}

mod js_list;
mod symbol_join;
mod symbol_text;

use symbol_text::SYMBOL_TO_STRING;

impl FnLower<'_, '_> {
    /// `StrConcat(a, b)`, flattened with any nested concatenations and `ToString`s.
    pub(super) fn str_concat(&mut self, a: &hir::Expr, b: &hir::Expr, ty: TyId) -> Operand {
        let mut parts = vec![];
        flatten(a, &mut parts, &mut |c| self.const_cond(c));
        flatten(b, &mut parts, &mut |c| self.const_cond(c));
        let ty = self.sub(ty);
        let fresh = parts
            .iter()
            .any(|p| matches!(p, Part::Str(e) if is_call(e)));
        if let [Part::Str(_) | Part::Text(_), Part::Str(_) | Part::Text(_)] = parts.as_slice() {
            if fresh {
                // `<!DOCTYPE html>${page()}`: the page's buffer may hold both (`build_sized`).
                return self.build_sized(&parts, ty);
            }
            // Two strings: std's `strConcat` allocates exactly once, at the exact size.
            let later = self.later_of(b);
            let va = self.expr_held(a, later);
            let vb = self.expr(b);
            let pa = self.operand_addr(va, STR);
            let pb = self.operand_addr(vb, STR);
            return self.concat(pa, pb, ty);
        }
        self.build_parts(&parts, ty)
    }

    /// Evaluate `parts` in order into one fresh builder: an owned string of type `ty`.
    pub(super) fn build_parts(&mut self, parts: &[Part], ty: TyId) -> Operand {
        if self.sized_once(parts) {
            return self.build_sized(parts, ty);
        }
        let cap = self.estimate_all(parts);
        let (buf, bp) = self.new_strbuf(cap);
        // Owned from the start: a part that throws or returns early frees the partial text.
        self.own_temp(buf, ty);
        self.push_parts(&bp, parts);
        Operand::Copy(Place::local(buf))
    }

    /// Can the builder be sized once from the parts' values: is there a string part (whose
    /// length is known only once it is evaluated), and is every formatted part a number or a
    /// boolean (a copy, so it can be formatted after the parts after it ran)?
    fn sized_once(&mut self, parts: &[Part]) -> bool {
        self.evaluable_first(parts) && parts.iter().any(|p| matches!(p, Part::Str(_)))
    }

    /// Can every part be evaluated before any is written ([`eval_parts`](Self::eval_parts)):
    /// does every string part finish (`fail()` has no string), and is every formatted part a
    /// number or a boolean (a copy, so it can be formatted after the parts after it ran)?
    pub(super) fn evaluable_first(&mut self, parts: &[Part]) -> bool {
        parts.iter().all(|p| match p {
            Part::Text(_) => true,
            Part::Str(e) => {
                let t = self.sub(e.ty);
                !matches!(self.cx.kind(t), TyKind::Never)
            }
            Part::Format(e, _) => {
                let t = self.sub(e.ty);
                matches!(
                    self.cx.kind(t),
                    TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool
                )
            }
        })
    }

    /// Evaluate every part of `parts` ([`evaluable_first`](Self::evaluable_first)) in order,
    /// each held against what the parts after it may do: their values, for
    /// [`push_part`](Self::push_part) (`None` for static text). A part that throws leaves
    /// nothing written anywhere.
    pub(super) fn eval_parts(&mut self, parts: &[Part]) -> Vec<Option<Operand>> {
        let mut later = vec![Later::default(); parts.len()];
        let mut acc = Later::default();
        for (i, p) in parts.iter().enumerate().rev() {
            later[i] = acc;
            if let Part::Str(e) | Part::Format(e, _) = p {
                let l = self.later_of(e);
                acc.locals |= l.locals;
                acc.memory |= l.memory;
            }
        }
        // A string part is read only when the builder is filled, after every later part ran: if
        // a later part may move the variable it reads (`${s}|${take(s)}`, which frees `s`), it is
        // held as if that part wrote the variable.
        for i in 0..parts.len() {
            let Part::Str(e) = &parts[i] else { continue };
            let Some(root) = root_local(e) else { continue };
            let moved = parts[i + 1..].iter().any(|p| match p {
                Part::Str(x) | Part::Format(x, _) => self.may_move_local(x, root),
                Part::Text(_) => false,
            });
            later[i].locals |= moved;
        }
        let mut values = Vec::with_capacity(parts.len());
        for (i, p) in parts.iter().enumerate() {
            values.push(match p {
                Part::Text(_) => None,
                Part::Str(e) if is_call(e) => {
                    let before = self.temps_now();
                    let v = self.expr_held(e, later[i]);
                    self.drop_arguments(&before, &v);
                    Some(v)
                }
                Part::Format(e, _) => match self.formatted_input(e) {
                    Some(copy) => Some(copy),
                    None => Some(self.expr_held(e, later[i])),
                },
                Part::Str(e) => Some(self.expr_held(e, later[i])),
            });
        }
        values
    }

    /// [`build_parts`](Self::build_parts) with one allocation: every part is evaluated first
    /// ([`eval_parts`](Self::eval_parts)), then the builder gets the static text's length plus
    /// the strings' byte lengths plus the widest a number can be, and the parts are appended. A
    /// long string part (a list of rows) no longer regrows the builder.
    fn build_sized(&mut self, parts: &[Part], ty: TyId) -> Operand {
        let values = self.eval_parts(parts);
        let mut fixed = 0u64;
        let mut cap: Option<Operand> = None;
        let mut lens = Vec::with_capacity(parts.len());
        for (p, v) in parts.iter().zip(&values) {
            fixed += self.fixed_width(p);
            lens.push(match (p, v) {
                (Part::Str(_), Some(v)) => {
                    let place = self.operand_place(v.clone(), STR);
                    let n = self.str_bytes(&place);
                    cap = Some(match cap {
                        Some(c) => self.u64_op(BinOp::Add, c, n.clone()),
                        None => n.clone(),
                    });
                    Some(n)
                }
                _ => None,
            });
        }
        let fixed = cint(fixed as i128, Ty::U64);
        let cap = match cap {
            Some(c) => self.u64_op(BinOp::Add, c, fixed),
            None => fixed,
        };
        let fresh = self.fresh_parts(parts, &values);
        if !fresh.is_empty() {
            return self.fill_reusing(parts, values, &lens, cap, &fresh, ty);
        }
        let (buf, bp) = self.new_strbuf_sized(cap);
        self.own_temp(buf, ty);
        for (p, v) in parts.iter().zip(values) {
            self.push_part(&bp, p, v);
        }
        Operand::Copy(Place::local(buf))
    }

    /// The bytes a part adds besides a string's length: its static text, or the widest a
    /// number or boolean can be.
    fn fixed_width(&mut self, p: &Part) -> u64 {
        match p {
            Part::Text(s) => s.len() as u64,
            Part::Format(e, _) => {
                let t = self.sub(e.ty);
                match self.cx.kind(t) {
                    TyKind::Bool => 5,
                    // `-0.0000032851837118293624`: JS's longest numbers are 25 bytes.
                    TyKind::Float(_) => 25,
                    _ => 20,
                }
            }
            Part::Str(_) => 0,
        }
    }

    /// Append an evaluated part to the builder at `bp`.
    pub(super) fn push_part(&mut self, bp: &Operand, p: &Part, v: Option<Operand>) {
        match (p, v) {
            (Part::Text(s), _) => self.push_text(bp, s),
            (Part::Format(e, _), Some(v)) => {
                let t = self.sub(e.ty);
                // A template's `${n}` (`TemplateToString` of an integer, sema's `TextInt`).
                let c = match self.cx.kind(t) {
                    TyKind::Int(it) if it.is_signed() => Construct::TextInt,
                    TyKind::Int(_) => Construct::TextUint,
                    _ => Construct::Format,
                };
                self.push_scalar_for(bp, v, t, c);
            }
            (Part::Str(_), Some(v)) => {
                let a = self.operand_addr(v, STR);
                self.push_str(bp, a);
            }
            _ => {}
        }
    }

    /// The address of a string part's value (`v`), or of a static one's text.
    fn part_addr(&mut self, p: &Part, v: &Option<Operand>) -> Operand {
        let v = match (p, v) {
            (Part::Text(s), _) => self.str_lit(s),
            (_, Some(v)) => v.clone(),
            _ => ice("a string part without a value"),
        };
        self.operand_addr(v, STR)
    }

    /// The string parts whose values are fresh: a call's result in a temporary this template
    /// owns (and drops), which nothing else can read. At most [`MAX_FRESH`] of them.
    fn fresh_parts(&self, parts: &[Part], values: &[Option<Operand>]) -> Vec<usize> {
        let owned = |p: &Place| {
            self.scopes.iter().any(|s| {
                s.drops
                    .iter()
                    .any(|d| matches!(d, DropEntry::Temp(t, _) if t == p))
            })
        };
        let mut out = vec![];
        for (i, (p, v)) in parts.iter().zip(values).enumerate() {
            let (Part::Str(e), Some(Operand::Copy(place))) = (p, v) else {
                continue;
            };
            if is_call(e) && place.proj.is_empty() && owned(place) && out.len() < MAX_FRESH {
                out.push(i);
            }
        }
        out
    }

    /// The builder of [`build_sized`](Self::build_sized) when string parts are fresh: the
    /// longest that can be reused ([`reusable_len`](Self::reusable_len)) becomes the builder,
    /// its buffer grown to `cap` with the parts before it written in front
    /// (`strbufAdopt`, which checks again and may refuse), and the parts after it are
    /// appended. Otherwise a new builder gets every part, or two strings are concatenated, as
    /// without fresh parts.
    fn fill_reusing(
        &mut self,
        parts: &[Part],
        values: Vec<Option<Operand>>,
        lens: &[Option<Operand>],
        cap: Operand,
        fresh: &[usize],
        ty: TyId,
    ) -> Operand {
        let buf = self.temp(STR);
        let bp = self.addr(Place::local(buf));
        let (end, fallback) = (self.new_block(), self.new_block());
        let len_of = |k: usize| {
            lens[k]
                .clone()
                .unwrap_or_else(|| ice("a fresh part without a length"))
        };
        // The longest fresh part whose buffer the runtime may reuse (checked again there).
        let mut best = cint(0, Ty::U64);
        let mut sel = cint(0, Ty::U64);
        for &k in fresh {
            let v = values[k]
                .clone()
                .unwrap_or_else(|| ice("a fresh part without a value"));
            let place = self.operand_place(v, STR);
            let len = self.reusable_len(&place, len_of(k));
            if fresh.len() == 1 {
                best = len;
                continue;
            }
            let gt = self.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Gt, len.clone(), best.clone()),
            );
            let gt = self.rvalue_temp(Ty::U64, Rvalue::Cast(gt, Ty::U64));
            let mask = self.u64_op(BinOp::Sub, cint(0, Ty::U64), gt);
            best = self.select(mask.clone(), len, best);
            sel = self.select(mask, cint(k as i128, Ty::U64), sel);
        }
        let any = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, best, cint(0, Ty::U64)));
        let dispatch = self.new_block();
        self.branch(any, dispatch, fallback);
        self.switch_to(dispatch);
        let chosen = (fresh.len() > 1).then_some(sel);
        for &k in fresh {
            let next = chosen.as_ref().map(|sel| {
                let is_k = self.rvalue_temp(
                    Ty::Bool,
                    Rvalue::Binary(BinOp::Eq, sel.clone(), cint(k as i128, Ty::U64)),
                );
                let (try_k, next) = (self.new_block(), self.new_block());
                self.branch(is_k, try_k, next);
                self.switch_to(try_k);
                next
            });
            let (head, owned_head) = self.head_of(&parts[..k], &values[..k], &lens[..k]);
            let part = values[k]
                .clone()
                .unwrap_or_else(|| ice("a fresh part without a value"));
            let part = self.operand_addr(part, STR);
            let (pa, ha, ca) = (
                ty::Str::arg(part),
                ty::Str::arg(head),
                ty::U64::arg(cap.clone()),
            );
            let ok = hooks::strbuf_adopt(self, pa, ha, ca, ty::Str::arg(bp.clone()))
                .emit(self)
                .op();
            if let Some(h) = owned_head {
                self.drop_glue(Place::local(h), ty);
            }
            let adopted = self.new_block();
            self.branch(ok, adopted, fallback);
            self.switch_to(adopted);
            for (p, v) in parts.iter().zip(&values).skip(k + 1) {
                self.push_part(&bp, p, v.clone());
            }
            self.goto(end);
            // The test for the next part continues here.
            if let Some(next) = next {
                self.switch_to(next);
            }
        }
        if chosen.is_some() {
            self.goto(fallback);
        }
        self.switch_to(fallback);
        if let [a @ (Part::Str(_) | Part::Text(_)), b @ (Part::Str(_) | Part::Text(_))] = parts {
            // Two strings: one exact allocation, as `str_concat` does without a fresh part.
            let a = self.part_addr(a, &values[0]);
            let b = self.part_addr(b, &values[1]);
            hooks::str_concat(self, ty::Str::arg(a), ty::Str::arg(b))
                .emit_to(self, Place::local(buf));
        } else {
            self.strbuf_new_at(cap, bp.clone());
            for (p, v) in parts.iter().zip(values) {
                self.push_part(&bp, p, v);
            }
        }
        self.goto(end);
        self.switch_to(end);
        self.own_temp(buf, ty);
        Operand::Copy(Place::local(buf))
    }

    /// After a fresh part's call (`before`: the temporaries owned before it, its value `v`): drop
    /// the call's argument temporaries now rather than at the end of the statement. The call
    /// has returned and nothing reads them any more; a string the result shares with one of
    /// them (`renderToStringSync(page())` returns the page element's markup) is then the
    /// result's alone, so the template can reuse its buffer.
    fn drop_arguments(&mut self, before: &[Place], v: &Operand) {
        let Operand::Copy(keep) = v else { return };
        if !keep.proj.is_empty() || self.dead() {
            return;
        }
        let Some(scope) = self.scopes.last_mut() else {
            return;
        };
        let mut done = vec![];
        let mut i = 0;
        while i < scope.drops.len() {
            match &scope.drops[i] {
                DropEntry::Temp(t, _) if t != keep && !before.contains(t) => {
                    done.push(scope.drops.remove(i))
                }
                _ => i += 1,
            }
        }
        for d in &done {
            self.drop_entry(d);
        }
    }

    /// The temporaries the innermost scope owns now (see `drop_arguments`).
    fn temps_now(&self) -> Vec<Place> {
        let Some(scope) = self.scopes.last() else {
            return vec![];
        };
        scope
            .drops
            .iter()
            .filter_map(|d| match d {
                DropEntry::Temp(t, _) => Some(t.clone()),
                _ => None,
            })
            .collect()
    }

    /// `len` when it is at least [`REUSE_MIN`] and the string at `place` is a heap string with
    /// a buffer of its own (not a slice, a literal or an inline string), else 0. Read inline,
    /// so most parts that can't be reused cost no runtime call; whether the string is the
    /// buffer's only reference is `strbufAdopt`'s to check.
    fn reusable_len(&mut self, place: &Place, len: Operand) -> Operand {
        let out = self.temp(Ty::U64);
        self.assign(Place::local(out), Rvalue::Use(cint(0, Ty::U64)));
        // First the length, which rules out the short parts most templates have with one
        // compare on a number already at hand.
        let big = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ge, len.clone(), cint(REUSE_MIN as i128, Ty::U64)),
        );
        let (form, take, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(big, form, done);
        self.switch_to(form);
        let w2 = self.rvalue_temp(
            Ty::U64,
            Rvalue::Use(Operand::Copy(proj(place, Proj::Field(2)))),
        );
        // A plain heap string's `w2` is 1 to `MAX_LEN` (rt_abi.md "Strings"); an inline
        // string's or a slice's has a high bit set, a literal's is 0.
        let below = self.u64_op(BinOp::Sub, w2, cint(1, Ty::U64));
        let heap = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Lt, below, cint(i32::MAX as i128, Ty::U64)),
        );
        // Whether this is the only reference is the runtime's to check: the count is atomic.
        self.branch(heap, take, done);
        self.switch_to(take);
        self.assign(Place::local(out), Rvalue::Use(len));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(Place::local(out))
    }

    /// The text of `parts` (evaluated: `values`, string lengths `lens`) as a string for
    /// `strbufAdopt`: its address, and the temporary to drop afterwards when it was
    /// built (static text alone is a literal).
    fn head_of(
        &mut self,
        parts: &[Part],
        values: &[Option<Operand>],
        lens: &[Option<Operand>],
    ) -> (Operand, Option<crate::vir::Local>) {
        if parts.iter().all(|p| matches!(p, Part::Text(_))) {
            let text: String = parts
                .iter()
                .map(|p| match p {
                    Part::Text(s) => *s,
                    _ => "",
                })
                .collect();
            let lit = self.str_lit(&text);
            return (self.operand_addr(lit, STR), None);
        }
        let mut cap = cint(0, Ty::U64);
        let mut fixed = 0;
        for (p, n) in parts.iter().zip(lens) {
            fixed += self.fixed_width(p);
            if let Some(n) = n {
                cap = self.u64_op(BinOp::Add, cap, n.clone());
            }
        }
        let cap = self.u64_op(BinOp::Add, cap, cint(fixed as i128, Ty::U64));
        // A head that may fit in 23 bytes (numbers are usually shorter than their widest)
        // starts inline, so a short one allocates nothing.
        let short = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Le, cap.clone(), cint(23 + fixed as i128, Ty::U64)),
        );
        let short = self.rvalue_temp(Ty::U64, Rvalue::Cast(short, Ty::U64));
        let mask = self.u64_op(BinOp::Sub, cint(0, Ty::U64), short);
        let cap = self.select(mask, cint(0, Ty::U64), cap);
        let (h, hp) = self.new_strbuf_sized(cap);
        for (p, v) in parts.iter().zip(values) {
            self.push_part(&hp, p, v.clone());
        }
        (hp, Some(h))
    }

    /// Evaluate `parts` in order, appending each to the string at address `bp`.
    pub(super) fn push_parts(&mut self, bp: &Operand, parts: &[Part]) {
        for p in parts {
            match p {
                Part::Text(s) => self.push_text(bp, s),
                Part::Format(e, f) => self.push_formatted(bp, e, *f),
                Part::Str(e) => {
                    let v = self.expr(e);
                    let a = self.operand_addr(v, STR);
                    self.push_str(bp, a);
                }
            }
        }
    }

    /// Expected byte length of the result, for the builder's initial capacity: exact for the
    /// static text, typical sizes for the rest (too small only costs one regrowth).
    fn estimate_all(&mut self, parts: &[Part]) -> u64 {
        let mut n = 0;
        for p in parts {
            n += match p {
                Part::Text(s) => s.len() as u64,
                Part::Str(_) => 16,
                Part::Format(e, _) => {
                    let t = self.sub(e.ty);
                    match self.cx.kind(t) {
                        // A number is most often a count or an index (`${x},${y}`): as short as
                        // an integer, so a short template stays inline.
                        TyKind::Int(_) | TyKind::Float(_) => 8,
                        TyKind::Bool => 5,
                        _ => 32,
                    }
                }
            };
        }
        n
    }

    /// Evaluate `e` and append its `console.log` text to the builder at `buf`, as conversion
    /// `f` writes it ([`Fmt`]: a symbol throws for a `TemplateToString`, and an object takes its
    /// class's `String(x)` entry with the hint `"default"` for a `ConcatToString`).
    pub(super) fn push_formatted(&mut self, buf: &Operand, e: &hir::Expr, f: Fmt) {
        // A field a constructor may leave unset, read in place: `undefined` where its slot holds
        // nothing (unset_reads.rs).
        if self.unset_soft_read(e) && self.narrowed_path_name(e).is_some() {
            let t = self.sub(e.ty);
            let p = self.place_expr(e);
            let after = self.when_slot_empty(&p, t, |lw| lw.push_text(buf, "undefined"));
            if !self.push_js_object(buf, &p, t) {
                self.push_js_string(buf, &p, t);
            }
            return self.unset_join(Some(after));
        }
        if self.unset_soft_read(e) {
            // Through a call's result the text is read from the value: tested there.
            self.note_unset_deref(e);
        }
        let v = match self.formatted_input(e) {
            Some(copy) => copy,
            None => self.expr(e),
        };
        let t = self.sub(e.ty);
        if let Some((p, n)) = self.option_scalar(t) {
            return self.push_option(buf, v, t, p, n);
        }
        match self.cx.kind(t) {
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool => self.push_scalar(buf, v, t),
            TyKind::Never => {}
            _ => {
                let p = self.place_of(v, t);
                if f == Fmt::Template && self.push_symbol_text(buf, &p, t) {
                    return;
                }
                // The `undefined` box of an unset array field (undefined_array.rs).
                let after = (self.cx.may_be_undefined_array(t))
                    .then(|| self.when_slot_empty(&p, t, |lw| lw.push_text(buf, "undefined")));
                let outer = std::mem::replace(&mut self.concat_hint, f == Fmt::Concat);
                if !self.push_js_object(buf, &p, t) {
                    self.push_js_string(buf, &p, t);
                }
                self.concat_hint = outer;
                self.unset_join(after);
            }
        }
    }

    /// Append `String(x)` of the value at `place` (#757): JS's `Array.prototype.toString` for
    /// arrays and tuples (the elements joined with ",", nested arrays the same way, `null` as
    /// empty text), also as the active member of a union, the `console.log` text for
    /// everything else.
    pub(super) fn push_js_string(&mut self, buf: &Operand, place: &Place, ty: TyId) {
        match self.cx.kind(ty) {
            TyKind::Array(e) => self.push_js_array(buf, place, ty, e),
            TyKind::Tuple(tys) => {
                for (i, &t) in tys.iter().enumerate() {
                    if i > 0 {
                        self.push_text(buf, ",");
                    }
                    let p = self.field_place(place, ty, i as u32);
                    self.push_js_element(buf, &p, t);
                }
            }
            TyKind::Option(e, n) if self.writes_js_list(e) || self.union_has_list(e) => {
                let (some_bb, none_bb, done) =
                    (self.new_block(), self.new_block(), self.new_block());
                let some = self.option_is_some(place, ty);
                self.branch(some, some_bb, none_bb);
                self.switch_to(none_bb);
                self.push_text(buf, n.word());
                self.goto(done);
                self.switch_to(some_bb);
                let payload = self.some_payload(place, ty);
                self.push_js_string(buf, &payload, e);
                self.goto(done);
                self.switch_to(done);
            }
            // `string | string[]`: the active member, an array joined as above (#1485).
            TyKind::Adt(..) if self.union_has_list(ty) => {
                self.for_each_variant(place, ty, |lw, v, parts| {
                    if let Some(l) = lw.variant_literal(ty, v) {
                        lw.push_literal(buf, &l, false);
                    }
                    for (pp, pt) in parts {
                        lw.push_js_string(buf, &pp, pt);
                    }
                });
            }
            _ => self.format_top(buf, place, ty),
        }
    }

    /// Whether [`push_js_string`](Self::push_js_string) writes values of `ty` as a JS list.
    pub(super) fn writes_js_list(&self, ty: TyId) -> bool {
        matches!(self.cx.kind(ty), TyKind::Array(_) | TyKind::Tuple(_))
    }

    /// An element of an array being written by [`push_js_string`](Self::push_js_string):
    /// `null` is empty text, a union member is written as itself, a class instance through its
    /// `toString()` (#818), and any other object as JS's default `Object.prototype.toString`
    /// writes it (`[object Object]`, `[object Map]`, ...). A symbol stops the program with JS's
    /// `TypeError`. Sema rejects the element types whose
    /// JS text comes from a method lowering cannot call (a struct's `toString()`, `Error`,
    /// `RegExp`; velt_sema's js_list.rs), except through a type parameter.
    fn push_js_element(&mut self, buf: &Operand, place: &Place, ty: TyId) {
        if self.push_to_string(buf, place, ty) {
            return;
        }
        if self.push_view_element(buf, place, ty) {
            return;
        }
        if let Some(tag) = self.object_tag(ty) {
            if self.push_sub_to_string(buf, place, ty, |lw| lw.push_text(buf, tag)) {
                return;
            }
            return self.push_text(buf, tag);
        }
        match self.cx.kind(ty) {
            TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool => {
                self.push_scalar(buf, Operand::Copy(place.clone()), ty)
            }
            // `[s].join()`, `String([s])`: JS's `Array.prototype.join` converts each element
            // with `ToString`, which throws for a symbol (sema rejects the direct conversions).
            TyKind::Symbol => self.fault_type_error(SYMBOL_TO_STRING),
            TyKind::Simd(s) => self.push_text(buf, &Self::simd_text(s)),
            TyKind::Option(e, _) => {
                let (some_bb, done) = (self.new_block(), self.new_block());
                let some = self.option_is_some(place, ty);
                self.branch(some, some_bb, done);
                self.switch_to(some_bb);
                let payload = self.some_payload(place, ty);
                self.push_js_element(buf, &payload, e);
                self.goto(done);
                self.switch_to(done);
            }
            TyKind::Shared(e) => {
                let bx = self.cx.shared_box(e);
                let inner = proj(&proj(place, Proj::Deref(Ty::Agg(bx))), Proj::Field(1));
                self.push_js_element(buf, &inner, e);
            }
            TyKind::Adt(..) if self.cx.is_union(ty) => {
                self.for_each_variant(place, ty, |lw, v, parts| {
                    if let Some(l) = lw.variant_literal(ty, v) {
                        lw.push_literal(buf, &l, false);
                    }
                    for (pp, pt) in parts {
                        lw.push_js_element(buf, &pp, pt);
                    }
                });
            }
            _ => self.push_js_string(buf, place, ty),
        }
    }

    /// What JS's `Object.prototype.toString` writes for an array element of type `ty` when it
    /// is an object (a class, struct or object literal, a `Map`, `Set` or promise); `None` for
    /// everything else (numbers, strings, enums, unions, arrays, ...).
    pub(super) fn object_tag(&mut self, ty: TyId) -> Option<&'static str> {
        match self.cx.kind(ty) {
            TyKind::Promise(..) => Some("[object Promise]"),
            TyKind::Adt(..)
                if self.cx.is_json_value(ty) || self.cx.is_union(ty) || self.is_enum(ty) =>
            {
                None
            }
            TyKind::Adt(..) if self.prelude_map(ty).is_some() => Some("[object Map]"),
            TyKind::Adt(..) if self.std_set(ty).is_some() => Some("[object Set]"),
            TyKind::Adt(..) if self.collection_subclass(ty).is_some() => {
                match self
                    .collection_subclass(ty)
                    .and_then(|(b, _)| self.prelude_map(b))
                {
                    Some(_) => Some("[object Map]"),
                    None => Some("[object Set]"),
                }
            }
            TyKind::Adt(..) => Some("[object Object]"),
            _ => None,
        }
    }
}
