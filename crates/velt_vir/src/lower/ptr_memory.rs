//! velt/ffi's `Ptr.read<S>` and `Ptr.write<S>` (`ptrRead`, `ptrWrite`, #3094): the `S` at
//! element `index` of a C pointer, `index` times `S`'s size past its address. `S` is a number,
//! `bool`, a C pointer or a C struct (sema's `c_memory.rs`), whose aggregate is C's layout
//! (`c_layout.rs`). A read checks the pointers in the value declared non-null, in nested C
//! structs too: C may have left one `NULL`, which a `Ptr<T>` never is (with the null niche it
//! would read as `null` once widened), so the program stops, naming the field. A `bool` in it
//! is its byte's truth to C, 0 or not.
//!
//! `cArrived<T>(v)` (velt/ffi's `Out.value`, #2187) reads a value C wrote the same way (its
//! `bool`s normalized, its non-null pointers checked), where it is read rather than when C
//! returns: a C function that fails often leaves its out-struct untouched, and a caller that tests
//! the result first never reads it.

use velt_sema::hir::{self, TyId, TyKind};

use super::operand::proj;
use super::{cint, unit, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Ty};

/// Where a value [`FnLower::stop_on_null`] checks came from, for its message.
#[derive(Clone, Copy)]
pub(super) enum Arrived<'a> {
    /// `Ptr.read`.
    Read,
    /// The struct result of this C function (c_struct_call.rs).
    Returned(&'a str),
    /// An `Out`'s `value` (`cArrived`).
    Out,
    /// Parameter `k` (from 1) of the `@export` function `name` (c_export_struct.rs).
    Param(&'a str, usize),
}

impl FnLower<'_, '_> {
    /// `ptrRead<S>(p, index)`, `ty` being `S`.
    pub(super) fn ptr_read(&mut self, p: &hir::Expr, index: &hir::Expr, ty: TyId) -> Operand {
        let ty = self.sub(ty);
        let t = self.vty(ty);
        let at = self.ptr_element(p, index, t);
        let place = proj(&self.operand_place(at.clone(), Ty::Ptr), Proj::Deref(t));
        let v = self.rvalue_temp(t, Rvalue::Use(Operand::Copy(place)));
        let held = self.operand_place(v.clone(), t);
        let base = self.rvalue_temp(Ty::U64, Rvalue::Cast(at, Ty::U64));
        self.normalize_bools(&held, ty, &base, 0);
        let s = self.cx.type_name(ty);
        self.stop_on_null(&held, ty, (&s, Arrived::Read), "");
        v
    }

    /// `cArrived<T>(v)`: `v`, read from where C wrote it (the `Out`'s field), as `ptr_read`
    /// reads: each `bool` in it is its byte's truth to C and its non-null pointers are checked. A
    /// `T` holding neither passes as it is.
    pub(super) fn c_arrived(&mut self, v: &hir::Expr, ty: TyId) -> Operand {
        let ty = self.sub(ty);
        let (pointers, bools) = (self.cx.holds_non_null_ptr(ty), self.cx.holds_bool(ty));
        if !pointers && !bools {
            return self.expr(v);
        }
        let t = self.vty(ty);
        // The bytes C wrote, before a load as `bool` narrows them: `v` is the field's place.
        let at = self.place_expr(v);
        let addr = self.addr(at.clone());
        let base = self.rvalue_temp(Ty::U64, Rvalue::Cast(addr, Ty::U64));
        let value = self.rvalue_temp(t, Rvalue::Use(Operand::Copy(at)));
        let held = self.operand_place(value.clone(), t);
        if bools {
            self.normalize_bools(&held, ty, &base, 0);
        }
        if pointers {
            let s = format!("Out<{}>", self.cx.type_name(ty));
            self.stop_on_null(&held, ty, (&s, Arrived::Out), "");
        }
        value
    }

    /// Makes each `bool` in the value at `place` (of type `ty`, read from `base + offset`) what
    /// its byte in C memory means to C: 0 is `false`, anything else `true`. A byte C memory holds
    /// is not always 0 or 1 (a `char`, or bytes the program wrote), and a `bool` holding 2 would
    /// print `true` and not be `=== true`.
    fn normalize_bools(&mut self, place: &Place, ty: TyId, base: &Operand, offset: u32) {
        match self.kind(ty) {
            TyKind::Bool => {
                let addr = self.u64_op(BinOp::Add, base.clone(), cint(offset.into(), Ty::U64));
                let at = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(addr, Ty::Ptr));
                let byte = proj(&self.operand_place(at, Ty::Ptr), Proj::Deref(Ty::U8));
                let byte = self.rvalue_temp(Ty::U8, Rvalue::Use(Operand::Copy(byte)));
                let set =
                    self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, byte, cint(0, Ty::U8)));
                self.assign(place.clone(), Rvalue::Use(set));
            }
            TyKind::Adt(d, _) if self.cx.c_struct(ty) => {
                let fields: Vec<TyId> = match self.cx.hir.def(d) {
                    hir::Def::Adt(a) => a.fields.iter().map(|f| f.ty).collect(),
                    _ => return,
                };
                let Ty::Agg(agg) = self.vty(ty) else {
                    return;
                };
                for (k, f) in fields.into_iter().enumerate() {
                    if !self.cx.holds_bool(f) {
                        continue;
                    }
                    let vf = self.cx.vir_field(ty, k as u32);
                    let at = self.cx.aggs[agg.0 as usize].fields[vf as usize].1;
                    let field = proj(place, Proj::Field(vf));
                    self.normalize_bools(&field, f, base, offset + at);
                }
            }
            _ => {}
        }
    }

    /// `ptrWrite<S>(p, index, s)`.
    pub(super) fn ptr_write(&mut self, p: &hir::Expr, index: &hir::Expr, s: &hir::Expr) -> Operand {
        let t = self.vty(s.ty);
        let at = self.ptr_element(p, index, t);
        let v = self.expr(s);
        let place = proj(&self.operand_place(at, Ty::Ptr), Proj::Deref(t));
        self.assign(place, Rvalue::Use(v));
        unit()
    }

    /// The address of element `index` of `p`, a pointer to `t`s.
    fn ptr_element(&mut self, p: &hir::Expr, index: &hir::Expr, t: Ty) -> Operand {
        let p = self.expr(p);
        let index = self.expr(index);
        let (size, _) = self.cx.size_align(t);
        let base = self.rvalue_temp(Ty::U64, Rvalue::Cast(p, Ty::U64));
        let offset = self.u64_op(BinOp::Mul, index, cint(size.into(), Ty::U64));
        let at = self.u64_op(BinOp::Add, base, offset);
        self.rvalue_temp(Ty::Ptr, Rvalue::Cast(at, Ty::Ptr))
    }

    /// Stops the program where a non-null pointer in the value at `place`, of type `ty`, is
    /// `NULL`: `ty` itself, or a field (of a field…) of C struct `s`, `path` being the fields
    /// above it; `from` says where the value came from, for the message.
    pub(super) fn stop_on_null(
        &mut self,
        place: &Place,
        ty: TyId,
        (s, from): (&str, Arrived),
        path: &str,
    ) {
        match self.kind(ty) {
            TyKind::Ptr(_) => {
                let word =
                    self.rvalue_temp(Ty::U64, Rvalue::Cast(Operand::Copy(place.clone()), Ty::U64));
                let null =
                    self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, word, cint(0, Ty::U64)));
                let (bad, ok) = (self.new_block(), self.new_block());
                self.branch(null, bad, ok);
                self.switch_to(bad);
                let msg = match (from, path.is_empty()) {
                    (Arrived::Out, _) => format!("Out.value: field `{path}` of the `{s}` read is NULL, and it is declared `Ptr<T>`, which is never NULL; declare it `Ptr<T> | null` if C may leave it NULL"),
                    (Arrived::Returned(f), _) => format!("C function `{f}`: field `{path}` of the `{s}` it returned is NULL, and it is declared `Ptr<T>`, which is never NULL; declare it `Ptr<T> | null` if C may leave it NULL"),
                    (Arrived::Param(f, k), _) => format!("C passed a `{s}` whose field `{path}` is NULL for parameter {k} of `{f}`, and it is declared `Ptr<T>`, which is never NULL; declare it `Ptr<T> | null` if C may pass NULL"),
                    (Arrived::Read, true) => format!("Ptr.read: the `{s}` read is NULL, and a C pointer declared `Ptr<T>` is never NULL; read a `Ptr<T> | null` where C may leave it NULL"),
                    (Arrived::Read, false) => format!("Ptr.read: field `{path}` of C struct `{s}` is NULL, and it is declared `Ptr<T>`, which is never NULL; declare it `Ptr<T> | null` if C may leave it NULL"),
                };
                self.panic_msg(&msg);
                self.terminate(vir::Terminator::Unreachable);
                self.switch_to(ok);
            }
            TyKind::Adt(d, _) if self.cx.c_struct(ty) => {
                let fields: Vec<(String, TyId)> = match self.cx.hir.def(d) {
                    hir::Def::Adt(a) => a.fields.iter().map(|f| (f.name.clone(), f.ty)).collect(),
                    _ => return,
                };
                for (k, (name, f)) in fields.into_iter().enumerate() {
                    if !self.cx.holds_non_null_ptr(f) {
                        continue;
                    }
                    let at = proj(place, Proj::Field(self.cx.vir_field(ty, k as u32)));
                    let path = match path.is_empty() {
                        true => name,
                        false => format!("{path}.{name}"),
                    };
                    self.stop_on_null(&at, f, (s, from), &path);
                }
            }
            _ => {}
        }
    }
}

impl super::Cx<'_> {
    /// Is `t` a `bool`, or a C struct holding one (in a nested C struct too)?
    pub(super) fn holds_bool(&self, t: TyId) -> bool {
        match self.kind(t) {
            TyKind::Bool => true,
            TyKind::Adt(d, _) if self.c_struct(t) => match self.hir.def(d) {
                hir::Def::Adt(a) => a.fields.iter().any(|f| self.holds_bool(f.ty)),
                _ => false,
            },
            _ => false,
        }
    }

    /// Does `t` hold a C pointer, a `usize` or an `isize` (in a nested C struct too): what is 8
    /// bytes in Velt and 4 in C on wasm32?
    pub(super) fn holds_word(&self, t: TyId) -> bool {
        match self.kind(t) {
            TyKind::Int(hir::IntTy::USize | hir::IntTy::ISize) | TyKind::Ptr(_) => true,
            TyKind::Option(inner, _) => self.holds_word(inner),
            TyKind::Adt(d, _) if self.c_struct(t) => match self.hir.def(d) {
                hir::Def::Adt(a) => a.fields.iter().any(|f| self.holds_word(f.ty)),
                _ => false,
            },
            _ => false,
        }
    }

    /// Is `t` a non-null C pointer, or a C struct holding one (in a nested C struct too)?
    pub(super) fn holds_non_null_ptr(&self, t: TyId) -> bool {
        match self.kind(t) {
            TyKind::Ptr(_) => true,
            TyKind::Adt(d, _) if self.c_struct(t) => match self.hir.def(d) {
                hir::Def::Adt(a) => a.fields.iter().any(|f| self.holds_non_null_ptr(f.ty)),
                _ => false,
            },
            _ => false,
        }
    }
}
