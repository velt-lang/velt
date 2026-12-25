//! A C call that passes or returns C structs by value (#2187 layer 3,
//! docs/internals/design/c-ffi.md "C structs"): the arguments as c_call.rs evaluates them, then
//! expanded as the target's C calling convention classifies the signature (`c_struct_abi`):
//!
//! - **In registers**: the struct is copied into a slot of its words (`I64` or `F64` eightbytes,
//!   or an AAPCS64 HFA's fields), zeroed first, whose words are the arguments, so no byte past
//!   the struct is read. On the AAPCS64 stack, zeros in the registers it leaves come first.
//! - **On the stack** (System V): a pointer to a copy, marked `CParam::ByVal`: the callee gets
//!   its own.
//! - **By reference** (Win64, AAPCS64 over 16 bytes): the address of a copy, a plain pointer.
//! - **A result in registers**: an `Agg` of its one to four words is the extern's result
//!   (`CRet::Words`), which the call writes whole and which is read back as the struct. (Writing a
//!   word into a slot field and reading the slot as the struct would hide the write from the
//!   optimizer, which keeps the fields of one aggregate apart from another's view of it.)
//! - **A result in memory**: the caller's slot, passed first (`CParam::Sret`).
//!
//! A struct that arrives from C (the result) has its non-null pointer fields checked, as
//! `Ptr.read` does (ptr_memory.rs). Targets without a classification here are an error at the
//! declaration. On wasm32 a struct holding a pointer, `usize` or `isize` crosses as its twin in
//! C's layout (c_struct_wasm.rs).

use velt_sema::hir::{self, CTy, DefId, TyId};

use super::c_call::{base_symbol, shown_signature, CDecl, CSig};
use super::{ice, unit, FnLower};
use crate::c_struct_abi::{self, Arg, Pass, Ret, StructShape};
use crate::vir::{
    self, AggId, CAbi, CParam, CRet, ExternFn, ExternId, Operand, Place, Proj, Rvalue, Ty,
};

/// The C function a [`FnLower::c_call_by_value`] calls.
pub(super) struct StructCall<'a> {
    pub def: DefId,
    pub symbol: &'a str,
    /// The declaration's result type.
    pub ret: TyId,
    pub span: velt_common::Span,
}

impl FnLower<'_, '_> {
    /// The call of `call` (C signature `c`) with the arguments c_call.rs evaluated: their VIR
    /// types (`Unit` for a struct), the operands, and each struct argument's type.
    pub(super) fn c_call_by_value(
        &mut self,
        call: StructCall,
        c: &hir::CImport,
        (ctys, cargs, structs): (Vec<Ty>, Vec<Operand>, Vec<Option<TyId>>),
    ) -> Operand {
        let ret_struct = (c.ret == CTy::Struct).then(|| self.sub(call.ret));
        let ret_vt = match ret_struct {
            Some(t) => self.cx.ty(t),
            None => super::c_call::c_vir(c.ret, false),
        };
        let dummy = |me: &mut Self| match ret_vt {
            Ty::Unit => unit(),
            t => Operand::Copy(Place::local(me.temp(t))),
        };
        if !self.by_value_supported(&call) {
            return dummy(self);
        }
        // Each struct's aggregate as C lays it out: its twin on wasm32 if it holds a word
        // (c_struct_wasm.rs), which the argument is copied into.
        let wasm = super::c_call::wasm32(&self.cx.target);
        let mut cargs = cargs;
        let mut aggs = Vec::with_capacity(structs.len());
        for (k, s) in structs.iter().enumerate() {
            aggs.push(
                s.map(|st| match wasm.then(|| self.wasm_twin(st)).flatten() {
                    Some(twin) => {
                        let vt = self.cx.ty(st);
                        let from = self.operand_place(cargs[k].clone(), vt);
                        let to = Place::local(self.temp(Ty::Agg(twin)));
                        self.twin_copy(&from, &to, st, true);
                        cargs[k] = Operand::Copy(to);
                        twin
                    }
                    None => self.agg_of(st),
                }),
            );
        }
        let ret_twin = ret_struct.and_then(|t| wasm.then(|| self.wasm_twin(t)).flatten());
        let ret_agg = ret_struct.map(|t| ret_twin.unwrap_or_else(|| self.agg_of(t)));
        let shapes: Vec<Arg> = (ctys.iter().zip(&aggs))
            .map(|(&t, a)| match a {
                Some(a) => Arg::Struct(self.struct_shape(*a)),
                None => Arg::Scalar(t),
            })
            .collect();
        let ret_shape = ret_agg.map(|a| self.struct_shape(a));
        let conv = c_struct_abi::conv(&self.cx.target)
            .unwrap_or_else(|| ice("a C struct by value on a target without a convention"));
        let declared = c.params.len();
        let variadic = c.variadic.then_some(declared);
        let plan = c_struct_abi::classify(conv, &shapes, ret_shape.as_ref(), variadic);
        // How many of the extern's parameters are the declared ones, for a variadic function.
        let mut fixed = None;
        let (mut vparams, mut cparams, mut vargs) = (vec![], vec![], vec![]);
        let sret = match plan.ret {
            Ret::Sret { size, align } => {
                let agg = ret_agg.unwrap_or_else(|| ice("an sret result that isn't a struct"));
                let slot = self.temp(Ty::Agg(agg));
                vparams.push(Ty::Ptr);
                cparams.push(CParam::Sret { size, align });
                vargs.push(self.addr(Place::local(slot)));
                Some(slot)
            }
            _ => None,
        };
        for (k, pass) in plan.args.iter().enumerate() {
            if k == declared && c.variadic {
                fixed = Some(vparams.len() as u32);
            }
            let arg = cargs[k].clone();
            match pass {
                Pass::Value => {
                    vparams.push(ctys[k]);
                    cparams.push(CParam::Value);
                    vargs.push(arg);
                }
                Pass::Words(words) | Pass::Stack { words, .. } => {
                    let st = aggs[k].unwrap_or_else(|| ice("words of a scalar argument"));
                    // Zeros in the registers a struct on the stack leaves unused (aapcs64.rs).
                    if let Pass::Stack { pad, .. } = pass {
                        for &t in pad {
                            vparams.push(t);
                            cparams.push(CParam::Value);
                            vargs.push(zero(t));
                        }
                    }
                    let slot = self.padded_copy(words, arg, st);
                    for (i, &w) in words.iter().enumerate() {
                        vparams.push(w);
                        cparams.push(CParam::Value);
                        vargs.push(Operand::Copy(Place {
                            local: slot,
                            proj: vec![Proj::Field(i as u32)],
                        }));
                    }
                }
                Pass::Indirect => {
                    // By reference: the address of a copy, which the callee may change.
                    let st = aggs[k].unwrap_or_else(|| ice("a scalar argument by reference"));
                    let copy = self.temp(Ty::Agg(st));
                    self.assign(Place::local(copy), Rvalue::Use(arg));
                    vparams.push(Ty::Ptr);
                    cparams.push(CParam::Value);
                    vargs.push(self.addr(Place::local(copy)));
                }
                &Pass::ByVal { size, align } => {
                    // A copy padded to whole eightbytes: Cranelift copies a stack argument in
                    // eightbytes (`StructArgument` of the size rounded up, abi.rs), as clang's
                    // argument slots are; the callee reads only the struct's bytes.
                    let st = aggs[k].unwrap_or_else(|| ice("a scalar argument by value"));
                    let words = vec![Ty::I64; size.div_ceil(8) as usize];
                    let copy = self.padded_copy(&words, arg, st);
                    vparams.push(Ty::Ptr);
                    cparams.push(CParam::ByVal { size, align });
                    vargs.push(self.addr(Place::local(copy)));
                }
            }
        }
        let (vret, cret) = match &plan.ret {
            Ret::Value => (ret_vt, CRet::Value),
            Ret::Words(w) => (Ty::Agg(self.words_agg(w)), CRet::Words),
            Ret::Sret { .. } => (Ty::Unit, CRet::Value),
        };
        if c.variadic && fixed.is_none() {
            // No variadic argument: every parameter is a declared one.
            fixed = Some(vparams.len() as u32);
        }
        let abi = CAbi {
            params: cparams,
            ret: cret,
            fixed,
        };
        let link = base_symbol(call.symbol);
        let same = match fixed {
            // A variadic function's call shape: its own extern (`CAbi::fixed`), whose declared
            // part agrees with the symbol's other extern, if any.
            Some(n) => self
                .cx
                .extern_signature(link)
                .is_none_or(|(ps, r, v)| v && r == vret && ps == &vparams[..n as usize]),
            None => self.cx.extern_signature(link).is_none_or(|(ps, r, _)| {
                let same_abi = (self.cx.extern_map.get(link))
                    .is_some_and(|id| self.cx.externs[id.0 as usize].c_abi.as_ref() == Some(&abi));
                ps == vparams.as_slice() && r == vret && same_abi
            }),
        };
        if !same {
            let (shown, sig) = (shown_signature(call.symbol, c), CSig::of(c));
            self.c_clash(call.def, (link, &shown, &sig), call.span);
            return dummy(self);
        }
        let decl = (self.cx.locs.as_ref())
            .and_then(|m| m.loc(call.span).map(|l| m.describe(l)))
            .unwrap_or_else(|| link.to_string());
        super::record::named("c_fn", || super::record::Say::say(&call.def));
        self.cx.c_symbols.entry(link.to_string()).or_insert(CDecl {
            span: call.span,
            at: decl.clone(),
            shown: shown_signature(call.symbol, c),
            sig: CSig::of(c),
        });
        let id = match fixed {
            Some(_) => self.cx.c_call_shape(link, vparams, vret, abi),
            None => self.cx.extern_sym_c(link, vparams, vret, false, Some(abi)),
        };
        self.cx.externs[id.0 as usize].c_decl = Some(decl);
        let dest = (vret != Ty::Unit).then(|| self.temp(vret));
        self.call(
            vir::Callee::Extern(id),
            vargs,
            dest.map(Place::local),
            false,
        );
        if c.errno {
            self.capture_errno(&c.library);
        }
        let Some(st) = ret_struct else {
            let Some(d) = dest else { return unit() };
            let result = Operand::Copy(Place::local(d));
            if c.ret == (CTy::Ptr { nullable: false }) {
                self.stop_if_null(result.clone(), &format!(
                    "C function `{link}` returned NULL, but its declaration's result is `Ptr<T>`: declare it `Ptr<T> | null`"
                ));
            }
            return result;
        };
        let sagg = ret_agg.unwrap_or_else(|| ice("a C struct result without an aggregate"));
        let place = match (&plan.ret, sret, dest) {
            (Ret::Sret { .. }, Some(slot), _) => Place::local(slot),
            (Ret::Words(_), _, Some(d)) => Place {
                local: d,
                proj: vec![Proj::Cast(sagg)],
            },
            _ => ice("a C struct result without a place"),
        };
        // A twin comes back in C's layout: widened into Velt's value.
        let place = match ret_twin {
            Some(_) => {
                let wide = Place::local(self.temp(ret_vt));
                self.twin_copy(&place, &wide, st, false);
                wide
            }
            None => place,
        };
        let s = self.cx.type_name(st);
        self.stop_on_null(
            &place,
            st,
            (&s, super::ptr_memory::Arrived::Returned(link)),
            "",
        );
        let out = self.temp(ret_vt);
        self.assign(Place::local(out), Rvalue::Use(Operand::Copy(place)));
        Operand::Copy(Place::local(out))
    }

    /// A `Ref<S>` argument `a` (`Ref<S> | null` if `nullable`, #2187): the address of a copy of
    /// the struct, borrowed for the call, so nothing C does reaches the caller's value; 0 for
    /// `null`.
    pub(super) fn ref_arg(&mut self, a: &hir::Expr, nullable: bool) -> Operand {
        let t = self.sub(a.ty);
        let v = self.expr(a);
        if !nullable {
            let vt = self.cx.ty(t);
            return self.ref_copy(v, vt, t);
        }
        let hir::TyKind::Option(inner, _) = self.cx.kind(t) else {
            ice("a `Ref<S> | null` that isn't an option")
        };
        let ot = self.cx.ty(t);
        let opt = self.operand_place(v, ot);
        let present = self.option_is_some(&opt, t);
        let out = self.temp(Ty::Ptr);
        let (some, none, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(present, some, none);
        self.switch_to(some);
        let payload = self.some_payload(&opt, t);
        let it = self.cx.ty(inner);
        let at = self.ref_copy(Operand::Copy(payload), it, inner);
        self.assign(Place::local(out), Rvalue::Use(at));
        self.goto(join);
        self.switch_to(none);
        self.assign(Place::local(out), Rvalue::Use(super::cint(0, Ty::Ptr)));
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(Place::local(out))
    }

    /// The address of a copy of `v`, a value of C struct `t` (VIR type `vt`), for a `Ref<S>`: in
    /// its twin on wasm32 if it holds a word (c_struct_wasm.rs), as C reads it there.
    fn ref_copy(&mut self, v: Operand, vt: Ty, t: TyId) -> Operand {
        let wasm = super::c_call::wasm32(&self.cx.target);
        if let Some(twin) = wasm.then(|| self.wasm_twin(t)).flatten() {
            let from = self.operand_place(v, vt);
            let to = Place::local(self.temp(Ty::Agg(twin)));
            self.twin_copy(&from, &to, t, true);
            return self.addr(to);
        }
        let copy = self.temp(vt);
        self.assign(Place::local(copy), Rvalue::Use(v));
        self.addr(Place::local(copy))
    }

    /// Whether C structs by value cross on this target, and in this declaration; an error at
    /// the declaration (once) if not.
    fn by_value_supported(&mut self, call: &StructCall) -> bool {
        if c_struct_abi::supported(&self.cx.target) {
            return true;
        }
        let why = format!(
            "is not supported on {} yet: x86-64 and arm64 (Linux, macOS, Windows) and wasm32 pass them",
            self.cx.target
        );
        if self.cx.c_clashes_reported.insert(call.def) {
            self.cx.c_clashes.push(
                velt_common::Diagnostic::error(
                    format!(
                        "C function `{}` takes or returns a C struct by value, which {why}",
                        base_symbol(call.symbol)
                    ),
                    call.span,
                )
                .with_note("a `Ptr<S>` to the struct crosses on every target"),
            );
        }
        false
    }

    /// A slot of `words` (zeroed first) holding `arg`, a C struct of aggregate `sagg`: a struct smaller
    /// than its words, or with tail padding, leaves bytes of them unwritten, which would cross as
    /// undefined bits.
    pub(super) fn padded_copy(&mut self, words: &[Ty], arg: Operand, sagg: AggId) -> vir::Local {
        let slot = self.words_slot(words);
        let zeros = words.iter().map(|&w| zero(w)).collect();
        let wagg = self.words_agg(words);
        self.assign(Place::local(slot), Rvalue::Aggregate(wagg, zeros));
        let view = Place {
            local: slot,
            proj: vec![Proj::Cast(sagg)],
        };
        self.assign(view, Rvalue::Use(arg));
        slot
    }

    /// The aggregate of C struct `t`.
    pub(super) fn agg_of(&mut self, t: TyId) -> AggId {
        crate::lower::record::answer("c_agg", t, |_| self.find_agg_of(t))
    }

    fn find_agg_of(&mut self, t: TyId) -> AggId {
        match self.cx.ty(t) {
            Ty::Agg(a) => a,
            _ => ice("a C struct that isn't an aggregate"),
        }
    }

    /// The C struct of aggregate `a` flattened for the classification: every scalar field at its
    /// offset.
    pub(super) fn struct_shape(&mut self, a: AggId) -> StructShape {
        let mut fields = vec![];
        flatten(&self.cx.aggs, a, 0, &mut fields);
        let l = &self.cx.aggs[a.0 as usize];
        StructShape {
            fields,
            size: l.size,
            align: l.align,
        }
    }

    /// The aggregate of `words`, laid out in order: what a struct crosses in (eightbytes, or an
    /// AAPCS64 HFA's fields), covering it whole.
    pub(super) fn words_agg(&mut self, words: &[Ty]) -> AggId {
        if let Some(&a) = self.cx.lay.c_words.get(words) {
            return a;
        }
        let a = self.cx.new_agg("c struct words".into(), words);
        self.cx.lay.c_words.insert(words.to_vec(), a);
        a
    }

    /// A slot of the aggregate of `words`.
    fn words_slot(&mut self, words: &[Ty]) -> vir::Local {
        let a = self.words_agg(words);
        self.temp(Ty::Agg(a))
    }
}

/// A zero of scalar type `t`.
fn zero(t: Ty) -> Operand {
    match t.is_float() {
        true => Operand::Const(vir::Const::Float(0.0), t),
        false => Operand::Const(vir::Const::Int(0), t),
    }
}

/// Appends the scalar fields of aggregate `a`, at `base`, nested aggregates flattened.
fn flatten(aggs: &[vir::AggLayout], a: AggId, base: u32, out: &mut Vec<(Ty, u32)>) {
    for &(t, off) in &aggs[a.0 as usize].fields {
        match t {
            Ty::Agg(inner) => flatten(aggs, inner, base + off, out),
            t => out.push((t, base + off)),
        }
    }
}

impl super::Cx<'_> {
    /// The extern of the calls of variadic C function `symbol` of one shape, which pass a C struct
    /// among their further arguments (`vir::CAbi::fixed`): `params` every argument's word. Kept
    /// out of the symbol's map, so the function's other calls keep its extern of the fixed
    /// parameters; backends declare the symbol once.
    pub(super) fn c_call_shape(
        &mut self,
        symbol: &str,
        params: Vec<Ty>,
        ret: Ty,
        c_abi: crate::vir::CAbi,
    ) -> ExternId {
        let same = |e: &ExternFn| {
            e.symbol == symbol
                && e.params == params
                && e.ret == ret
                && e.c_abi.as_ref() == Some(&c_abi)
        };
        if let Some(&id) = (self.c_shapes.iter()).find(|id| same(&self.externs[id.0 as usize])) {
            return id;
        }
        let id = ExternId(self.externs.len() as u32);
        self.externs.push(ExternFn {
            symbol: symbol.to_string(),
            params,
            ret,
            noreturn: false,
            host: None,
            c_decl: None,
            variadic: true,
            c_abi: Some(c_abi),
        });
        self.c_shapes.push(id);
        id
    }
}
