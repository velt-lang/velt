//! `xs.join(sep)` of an array whose elements may be symbols (`symbol[]`, `(string | symbol)[]`,
//! `symbol[][]`, `(symbol | null)[]`) in a program's code: JS's `ToString` of a symbol element
//! throws a `TypeError` (#4376). std's `join` (array_edit.velt, array_nested.velt) writes each
//! element as `${[x]}` does, and a fault inside std reaches neither the caller's `catch` nor
//! its location (any_not_fn.rs `fault_type_error`), so here the same loop is lowered in the
//! caller: each element as [`push_js_element`](FnLower::push_js_element) writes it, `sep`
//! between them. The standard library's own calls stay std's.

use velt_sema::hir::{self, TyId, TyKind};

use super::super::operand::proj;
use super::super::sequence::Later;
use super::super::{cint, FnLower};
use super::STR;
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

/// Deeper than this, an element type is not looked into (recursive types).
const MAX_DEPTH: u32 = 16;

impl FnLower<'_, '_> {
    /// The call of std function `name` with `args`, of type `ty`, lowered inline when it is an
    /// array's `join` that may meet a symbol, in a program's code (module docs); `None`
    /// otherwise.
    pub(in crate::lower) fn symbol_join(
        &mut self,
        name: &str,
        args: &[hir::Expr],
        ty: TyId,
    ) -> Option<Operand> {
        if !(name.starts_with("std/prelude/array_") && name.ends_with(".join")) {
            return None;
        }
        let recv = args.first()?;
        let rt = self.sub(recv.ty);
        let TyKind::Array(e) = self.cx.kind(rt) else {
            return None;
        };
        if !self.user_body || args.len() > 2 || !self.meets_symbol(e, 0) {
            return None;
        }
        let sep = args.get(1);
        let later = sep.map_or(Later::default(), |s| self.later_of(s));
        let rv = self.expr_held(recv, later);
        let sep = sep.map(|s| {
            let v = self.expr_held(
                s,
                Later {
                    locals: true,
                    only: None,
                    memory: true,
                    converts: false,
                },
            );
            self.operand_addr(v, STR)
        });
        let place = self.place_of(rv, rt);
        let (buf, bp) = self.new_strbuf(16);
        // Owned from the start: an element that throws frees the partial text.
        self.own_temp(buf, ty);
        let arr = self.content(&place, rt);
        let len = Operand::Copy(proj(&arr, Proj::Field(1)));
        let k = self.temp(Ty::U64);
        self.assign(Place::local(k), Rvalue::Use(cint(0, Ty::U64)));
        self.count_loop(k, len, |lw, k| {
            let first = lw.rvalue_temp(
                Ty::Bool,
                Rvalue::Binary(BinOp::Eq, k.clone(), cint(0, Ty::U64)),
            );
            let (sep_bb, elem_bb) = (lw.new_block(), lw.new_block());
            lw.branch(first, elem_bb, sep_bb);
            lw.switch_to(sep_bb);
            match &sep {
                Some(a) => lw.push_str(&bp, a.clone()),
                None => lw.push_text(&bp, ","),
            }
            lw.goto(elem_bb);
            lw.switch_to(elem_bb);
            let p = lw.elem_place(&arr, k, e);
            lw.push_js_element(&bp, &p, e);
        });
        Some(Operand::Copy(Place::local(buf)))
    }

    /// Can an element of type `t` be, or hold at any depth (nested arrays, tuples, optionals,
    /// union members), a symbol?
    fn meets_symbol(&mut self, t: TyId, depth: u32) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        match self.cx.kind(t) {
            TyKind::Symbol => true,
            TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => {
                self.meets_symbol(e, depth + 1)
            }
            TyKind::Tuple(tys) => tys.iter().any(|&m| self.meets_symbol(m, depth + 1)),
            TyKind::Adt(..) if self.cx.is_union(t) => {
                let members = self.union_members(t);
                members.into_iter().any(|m| self.meets_symbol(m, depth + 1))
            }
            _ => false,
        }
    }
}
