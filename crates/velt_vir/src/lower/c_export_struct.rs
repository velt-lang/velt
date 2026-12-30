//! An `@export` function taking or returning C structs by value (#2187,
//! docs/internals/design/c-ffi.md "Exported functions"): the callee's side of the target's C
//! calling convention, classified as a call of it is (`c_struct_abi`), which
//! `vir::Function::c_abi` states for the backends.
//!
//! - **A struct in registers** arrives as its words (after the zeros of an AAPCS64 struct on the
//!   stack, unread), which are written into a slot of their aggregate whole and read as the
//!   struct.
//! - **On the stack** (System V, `CParam::ByVal`) and **by reference** (Win64, AAPCS64 over 16
//!   bytes) it arrives as a pointer to the caller's copy, read through.
//! - **A result in registers** is returned as its words: the struct copied into a slot of them,
//!   zeroed first, returned whole (`CRet::Words`). **A result in memory** is written through the
//!   slot the caller passes first (`CParam::Sret`).
//!
//! A struct that arrives from C has its non-null pointer fields checked, as `Ptr.read` does.

use velt_sema::hir::{CTy, TyId};

use super::{ice, FnLower};
use crate::c_struct_abi::{self, Arg, Pass, Ret};
use crate::vir::{self, CAbi, CParam, CRet, Operand, Place, Proj, Rvalue, Ty};

/// Where a declared parameter of an export arrives among the function's parameters.
pub(super) enum Arrives {
    /// As its own parameter, this one.
    Scalar(usize),
    /// A struct as these words, from this parameter on.
    Words(usize, Vec<Ty>),
    /// A struct through the pointer of this parameter.
    Pointer(usize),
}

/// The C signature of an export with C structs.
pub(super) struct ExportAbi {
    /// The function's parameters.
    pub params: Vec<Ty>,
    /// Each declared parameter's.
    pub arrives: Vec<Arrives>,
    /// The function's result.
    pub ret: Ty,
    /// Whether the first parameter is the result's slot.
    pub sret: bool,
    pub abi: CAbi,
}

impl FnLower<'_, '_> {
    /// The C signature of an export of C parameters `cparams` (of types `tys`) and result `cret`
    /// (of type `ret`), as the target's convention classifies it.
    pub(super) fn export_abi(
        &mut self,
        (cparams, tys): (&[CTy], &[TyId]),
        (cret, ret): (CTy, TyId),
    ) -> ExportAbi {
        let mut shapes = vec![];
        for (k, &ct) in cparams.iter().enumerate() {
            shapes.push(match ct {
                CTy::Struct => {
                    let a = self.agg_of(tys[k]);
                    Arg::Struct(self.struct_shape(a))
                }
                ct => Arg::Scalar(super::c_call::c_vir(ct, false)),
            });
        }
        let ret_shape = (cret == CTy::Struct).then(|| {
            let a = self.agg_of(ret);
            self.struct_shape(a)
        });
        let conv = c_struct_abi::conv(&self.cx.target)
            .unwrap_or_else(|| ice("an export with a C struct on a target without a convention"));
        let plan = c_struct_abi::classify(conv, &shapes, ret_shape.as_ref(), None);
        let (mut params, mut cps, mut arrives) = (vec![], vec![], vec![]);
        let sret = matches!(plan.ret, Ret::Sret { .. });
        if let Ret::Sret { size, align } = plan.ret {
            params.push(Ty::Ptr);
            cps.push(CParam::Sret { size, align });
        }
        for (k, pass) in plan.args.iter().enumerate() {
            let mut push = |t: Ty, cp: CParam| {
                params.push(t);
                cps.push(cp);
            };
            arrives.push(match pass {
                Pass::Value => {
                    let Arg::Scalar(t) = shapes[k] else {
                        ice("a struct parameter passed as a scalar")
                    };
                    push(t, CParam::Value);
                    Arrives::Scalar(params.len() - 1)
                }
                Pass::Words(words) | Pass::Stack { words, .. } => {
                    if let Pass::Stack { pad, .. } = pass {
                        for &t in pad {
                            push(t, CParam::Value);
                        }
                    }
                    let at = params.len();
                    for &t in words {
                        params.push(t);
                        cps.push(CParam::Value);
                    }
                    Arrives::Words(at, words.clone())
                }
                &Pass::ByVal { size, align } => {
                    push(Ty::Ptr, CParam::ByVal { size, align });
                    Arrives::Pointer(params.len() - 1)
                }
                Pass::Indirect => {
                    push(Ty::Ptr, CParam::Value);
                    Arrives::Pointer(params.len() - 1)
                }
            });
        }
        let (vret, cr) = match &plan.ret {
            Ret::Value => (super::c_call::c_vir(cret, false), CRet::Value),
            Ret::Words(w) => (Ty::Agg(self.words_agg(w)), CRet::Words),
            Ret::Sret { .. } => (Ty::Unit, CRet::Value),
        };
        ExportAbi {
            params,
            arrives,
            ret: vret,
            sret,
            abi: CAbi {
                params: cps,
                ret: cr,
                fixed: None,
            },
        }
    }

    /// A local holding struct parameter `k` (from 0) of export `name`, of type `st`, as it
    /// arrives (`how`) in the function's parameters `locals`; a NULL in a non-null pointer field
    /// stops the program.
    pub(super) fn export_struct_param(
        &mut self,
        how: &Arrives,
        locals: &[vir::Local],
        (st, k, name): (TyId, usize, &str),
    ) -> vir::Local {
        let vt = self.cx.ty(st);
        let Ty::Agg(sagg) = vt else {
            ice("a C struct that isn't an aggregate")
        };
        let out = self.temp(vt);
        let value = match how {
            Arrives::Words(at, words) => {
                let wagg = self.words_agg(words);
                let slot = self.temp(Ty::Agg(wagg));
                let ws = (0..words.len())
                    .map(|i| Operand::Copy(Place::local(locals[at + i])))
                    .collect();
                self.assign(Place::local(slot), Rvalue::Aggregate(wagg, ws));
                Place {
                    local: slot,
                    proj: [Proj::Cast(sagg)].into(),
                }
            }
            &Arrives::Pointer(i) => Place {
                local: locals[i],
                proj: [Proj::Deref(vt)].into(),
            },
            Arrives::Scalar(_) => ice("a struct parameter that arrives as a scalar"),
        };
        self.assign(Place::local(out), Rvalue::Use(Operand::Copy(value)));
        let s = self.cx.type_name(st);
        let from = super::ptr_memory::Arrived::Param(name, k + 1);
        self.stop_on_null(&Place::local(out), st, (&s, from), "");
        out
    }

    /// The value an export returns for struct result `v` (of type `st`): its words, or nothing
    /// once it is written through the slot `slot` (the first parameter) points at.
    pub(super) fn export_struct_result(
        &mut self,
        v: Operand,
        st: TyId,
        abi: &ExportAbi,
        slot: Option<vir::Local>,
    ) -> Operand {
        let vt = self.cx.ty(st);
        let Ty::Agg(sagg) = vt else {
            ice("a C struct that isn't an aggregate")
        };
        if abi.sret {
            let slot = slot.unwrap_or_else(|| ice("an sret export without its slot"));
            let at = Place {
                local: slot,
                proj: [Proj::Deref(vt)].into(),
            };
            self.assign(at, Rvalue::Use(v));
            return super::unit();
        }
        let Ty::Agg(wagg) = abi.ret else {
            ice("a struct result in registers that isn't words")
        };
        let words: Vec<Ty> = (self.cx.aggs[wagg.0 as usize].fields.iter())
            .map(|&(t, _)| t)
            .collect();
        let words = self.padded_copy(&words, v, sagg);
        Operand::Copy(Place::local(words))
    }
}
