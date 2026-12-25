//! Calls of C functions (`declare c("lib") function`, docs/internals/design/c-ffi.md): a direct
//! call with the target's C calling convention, the arguments as the declaration types them,
//! and `errno` captured right after it when the declaration asks (`lastOsError()` reads it).
//! On `wasm32-wasip1`, std may call the C library `c`, which is wasi-libc
//! (docs/internals/design/wasi-libc.md). Any other WebAssembly call can't be made: an error once
//! lowering is done (extern_args.rs `unavailable_diagnostics`). `declare c const` is read here too.

use velt_sema::hir::{self, CTy, DefId, IntTy, TyId, TyKind};

use super::array_view::ViewFlush;
use super::extern_args::Arg;
use super::{cint, ice, unit, Cx, FnLower};
use crate::c_abi;
use crate::vir::{self, Operand, Place, Rvalue, Ty, STR_AGG};

const STR_BYTES_OF: &str = velt_common::std_hook!(ffi_str_bytes_of);
const C_STRING_BYTES: &str = velt_common::std_hook!(ffi_c_string_bytes);

/// An argument evaluated, before the call reads what it needs of it.
enum CArg {
    /// The C argument itself.
    Ready(Operand),
    /// A buffer: its data pointer is read at the call, after every argument (a later one may
    /// grow an array an earlier one names).
    Buffer(Arg),
    /// A string (a `StrBytes` argument, well-formed): where its bytes are is read at the call.
    Str(Operand),
    /// An object (`Out`): the address of its field `name` is taken at the call.
    Field(Place, TyId, &'static str),
    /// A C struct by value, of the type: passed as the C calling convention says
    /// (c_struct_call.rs).
    Struct(Operand, TyId),
    /// A `NativeHandle`'s block, for a `Ptr<T>` parameter: entered at the call (c_handles.rs).
    Handle(Operand),
}

/// The first C declaration of a symbol: where it is and how it reads, for the error of a second
/// signature.
pub(super) struct CDecl {
    pub span: velt_common::Span,
    /// `path:line:col`.
    pub at: String,
    /// `abs$i8(i8): i32`.
    pub shown: String,
    /// Its C signature, which every other declaration of the symbol must pass.
    pub sig: CSig,
}

impl FnLower<'_, '_> {
    /// A call of the C function `def` (an `ExternFnDef` with `c`).
    pub(super) fn c_call(&mut self, def: DefId, args: &[hir::Expr]) -> Operand {
        let hir::Def::ExternFn(x) = self.cx.hir.def(def) else {
            ice("not an extern")
        };
        let Some(c) = x.c.clone() else {
            ice("not a C function")
        };
        let (symbol, ret) = (x.symbol.clone(), x.ret);
        if !self.c_callable(x.span, &c.library) && !self.js_host_links(x.span, &c.library, &symbol)
        {
            super::record::own("a C function the target hasn't");
            self.cx
                .unavailable
                .push((def, self.cx.cur_def, self.cx.user_site));
            for a in args {
                self.system_arg_effects(a);
            }
            return match self.cx.ty(ret) {
                Ty::Unit => unit(),
                vt => Operand::Copy(Place::local(self.temp(vt))),
            };
        }
        let fixed = c.params.len();
        if args.len() < fixed || (!c.variadic && args.len() > fixed) {
            // Sema reported the call (it leaves one with too few arguments without any): an
            // error here too, with no argument read that isn't there.
            let at = (args.first()).map_or(x.span, |a| a.span);
            let (least, dots) = match c.variadic {
                true => ("at least ", " before its `...`"),
                false => ("", ""),
            };
            let s = if fixed == 1 { "" } else { "s" };
            self.cx.c_clashes.push(velt_common::Diagnostic::error(
                format!(
                    "C function `{}` takes {least}{fixed} argument{s}{dots}, but {} were supplied",
                    base_symbol(&symbol),
                    args.len()
                ),
                at,
            ));
            for a in args {
                self.system_arg_effects(a);
            }
            return match self.cx.ty(ret) {
                Ty::Unit => unit(),
                vt => Operand::Copy(Place::local(self.temp(vt))),
            };
        }
        let mut ctys = vec![];
        let mut vals = vec![];
        let laters = self.later_each(args);
        let callee = format!("C function `{}`", base_symbol(&symbol));
        let wasm = wasm32(&self.cx.target);
        // A variadic function's further arguments, each as what it is (sema checked it is a
        // scalar, a pointer or a C struct C's `...` takes).
        let types: Vec<CTy> = (c.params.iter().copied())
            .chain(
                args[c.params.len().min(args.len())..]
                    .iter()
                    .map(|a| self.vararg_cty(a.ty)),
            )
            .collect();
        let mut written: Vec<(Place, TyId)> = vec![];
        for (k, ((a, t), later)) in args.iter().zip(&types).zip(laters).enumerate() {
            ctys.push(c_vir(*t, wasm));
            if let CTy::Buf { .. } = t {
                let name = format!("argument {}", k + 1);
                let arg = match self.system_view(&callee, &name, a, later) {
                    Some(v) => v,
                    None => {
                        self.note_held_buffer(a, later);
                        let v = self.expr(a);
                        let v = self.hold_buffer(v, a.ty, later);
                        let t = self.sub(a.ty);
                        let vt = self.cx.ty(t);
                        Arg::Value(self.operand_place(v, vt), t)
                    }
                };
                let at_ty = self.sub(a.ty);
                if let TyKind::Array(e) = self.kind(at_ty) {
                    let at = self.cx.user_span(a.span);
                    self.cx.refuse_word_struct(e, "an array of", at);
                }
                // C may write into a buffer that is not `readonly`: where that is a view of
                // another array (array_view.rs), its mirror, which goes back after the call.
                if let (
                    CTy::Buf { readonly: false },
                    Arg::Value(p, at)
                    | Arg::Sub {
                        place: p, t: at, ..
                    },
                ) = (t, &arg)
                {
                    if self.cx.array_view(*at) {
                        written.push((p.clone(), *at));
                    }
                }
                vals.push(CArg::Buffer(arg));
                continue;
            }
            if let CTy::StrBytes = t {
                let d = self.ffi_hook(STR_BYTES_OF);
                let s = self.call_def(d, vec![], vec![], std::slice::from_ref(a));
                vals.push(CArg::Str(s));
                continue;
            }
            if let CTy::CString = t {
                // Its bytes (read-only, NUL-terminated), held for the statement. A proxy's `get`
                // trap could give other bytes, without the NUL: refused.
                let v = self.expr(a);
                let obj = self.operand_place(v, Ty::Ptr);
                self.proxy_guard(&obj);
                let d = self.ffi_hook(C_STRING_BYTES);
                let bytes = self.call_def(d, vec![], vec![Operand::Copy(obj)], &[]);
                let bt = self.cx.fn_def(d).ret;
                let vt = self.cx.ty(bt);
                vals.push(CArg::Buffer(Arg::Value(self.operand_place(bytes, vt), bt)));
                continue;
            }
            if let CTy::Out = t {
                let (at, out) = (self.cx.user_span(a.span), self.sub(a.ty));
                self.cx.check_out_alignment(out, at);
                if let TyKind::Adt(_, targs) = self.kind(out) {
                    if let Some(&value) = targs.first() {
                        self.cx.refuse_word_struct(value, "an `Out` of", at);
                    }
                }
                let v = self.expr(a);
                let obj = self.operand_place(v, Ty::Ptr);
                vals.push(CArg::Field(obj, self.sub(a.ty), "held"));
                continue;
            }
            if let CTy::Ref { nullable } = *t {
                let v = self.ref_arg(a, nullable);
                vals.push(CArg::Ready(v));
                continue;
            }
            if let CTy::Struct = t {
                let v = self.expr(a);
                vals.push(CArg::Struct(v, self.sub(a.ty)));
                continue;
            }
            if let CTy::Ptr { .. } = t {
                if let Some(b) = self.handle_arg(a) {
                    vals.push(CArg::Handle(b));
                    continue;
                }
            }
            let v = match t {
                // `Ptr<T>` and `Ptr<T> | null` are C's pointer word already (#3094); a
                // `@repr("transparent")` struct of one passes it.
                CTy::Ptr { .. } => {
                    let v = self.expr(a);
                    // Read now, as the other arms: a later argument may reassign the variable.
                    let (v, ty) = self.unwrap_transparent(v, a.ty);
                    self.freeze(v, ty)
                }
                CTy::Null => {
                    self.expr(a);
                    cint(0, Ty::Ptr)
                }
                _ => {
                    let v = self.expr(a);
                    // A `@repr("transparent")` struct passes its field (`collect::c_sig`).
                    let (v, ty) = self.unwrap_transparent(v, a.ty);
                    let v = self.freeze(v, ty);
                    match (narrow(*t, wasm), c_vir(*t, wasm)) {
                        (true, ct) => self.rvalue_temp(ct, Rvalue::Cast(v, ct)),
                        (false, _) => v,
                    }
                }
            };
            // C's default argument promotions, for a variadic argument.
            let v = match (k >= c.params.len(), promoted(*t, wasm)) {
                (true, Some(pt)) => {
                    *ctys
                        .last_mut()
                        .unwrap_or_else(|| ice("a C argument's type")) = pt;
                    self.rvalue_temp(pt, Rvalue::Cast(v, pt))
                }
                _ => v,
            };
            vals.push(CArg::Ready(v));
        }
        let mut cargs = vec![];
        let mut structs = vec![];
        let handles: Vec<Operand> = (vals.iter())
            .filter_map(|v| match v {
                CArg::Handle(b) => Some(b.clone()),
                _ => None,
            })
            .collect();
        let mut entered = self.enter_handles(&handles).into_iter();
        for v in vals {
            structs.push(match &v {
                CArg::Struct(_, t) => Some(*t),
                _ => None,
            });
            cargs.push(match v {
                CArg::Ready(o) => o,
                CArg::Struct(o, _) => o,
                CArg::Handle(_) => entered
                    .next()
                    .unwrap_or_else(|| ice("a handle argument not entered")),
                CArg::Buffer(arg) => {
                    let view = match &arg {
                        Arg::Value(p, t) | Arg::Sub { place: p, t, .. } => {
                            (written.iter().any(|(w, _)| w == p)).then(|| (p.clone(), *t))
                        }
                        _ => None,
                    };
                    let p = self.buffer(Some(arg)).0;
                    if let Some((place, t)) = view {
                        // Its mirror is synced now: kept as it is, to tell what C changes.
                        self.view_keep(Operand::Copy(place), t);
                    }
                    self.never_null(p)
                }
                CArg::Str(s) => {
                    let p = self.operand_place(s, Ty::Agg(STR_AGG));
                    self.str_data(&p)
                }
                CArg::Field(obj, t, name) => {
                    let (field, _) = self.class_field(&obj, t, name);
                    self.addr(field)
                }
            });
        }
        self.publish_before_c(x.span);
        let std = self.cx.locs.as_ref().is_some_and(|m| m.is_std(x.span));
        self.foreign_before_c(std);
        if c.ret == CTy::Struct || structs.iter().any(Option::is_some) {
            let call = super::c_struct_call::StructCall {
                def,
                symbol: &symbol,
                ret,
                span: x.span,
            };
            let result = self.c_call_by_value(call, &c, (ctys, cargs, structs));
            self.leave_handles(&handles);
            return result;
        }
        let cret = c_vir(c.ret, wasm);
        let link = base_symbol(&symbol);
        let decl = (self.cx.locs.as_ref())
            .and_then(|m| m.loc(x.span).map(|l| m.describe(l)))
            .unwrap_or_else(|| link.to_string());
        let shown = shown_signature(&symbol, &c);
        let sig = CSig::of(&c);
        // Another declaration of the symbol (or the compiler's own use) may have fixed its
        // signature with other Velt types: of the same C signature, this call passes its
        // arguments as those types (the same bits), and anything else is a clash.
        let (vparams, vret) = match self.cx.extern_signature(link) {
            None => (ctys[..fixed].to_vec(), cret),
            Some((ps, r, v)) => {
                let (ps, same_vir) = (
                    ps.to_vec(),
                    ps == &ctys[..fixed] && r == cret && v == c.variadic,
                );
                let words = [
                    Ty::Ptr,
                    c_vir(CTy::Int(IntTy::USize), wasm),
                    c_vir(CTy::Int(IntTy::ISize), wasm),
                ];
                // A declaration passing C structs by value (c_struct_call.rs) fixed the symbol's
                // calling convention beyond its VIR types: no plain declaration shares it.
                let by_value = (self.cx.extern_map.get(link))
                    .is_some_and(|id| self.cx.externs[id.0 as usize].c_abi.is_some());
                let other = self.cx.c_symbols.get(link);
                let compatible = !by_value
                    && (same_vir
                        || match other {
                            Some(o) => o.sig.same(&sig),
                            // The compiler's own use: a word for a pointer it passes.
                            None => {
                                v == c.variadic
                                    && ps.len() == fixed
                                    && (ps
                                        .iter()
                                        .zip(&c.params)
                                        .zip(&ctys)
                                        .chain([((&r, &c.ret), &cret)]))
                                    .all(|((&have, &t), &want)| {
                                        have == want
                                            || (class(t) == CClass::Word && words.contains(&have))
                                    })
                            }
                        });
                if !compatible {
                    self.c_clash(def, (link, &shown, &sig), x.span);
                    self.leave_handles(&handles);
                    return match cret {
                        Ty::Unit => unit(),
                        t => Operand::Copy(Place::local(self.temp(t))),
                    };
                }
                (ps, r)
            }
        };
        for (k, want) in vparams.iter().enumerate() {
            if ctys[k] != *want {
                let v = cargs[k].clone();
                cargs[k] = self.rvalue_temp(*want, Rvalue::Cast(v, *want));
            }
        }
        super::record::named("c_fn", || super::record::Say::say(&def));
        self.cx.c_symbols.entry(link.to_string()).or_insert(CDecl {
            span: x.span,
            at: decl.clone(),
            shown,
            sig,
        });
        let id = self.cx.extern_sym_c(link, vparams, vret, c.variadic, None);
        self.cx.externs[id.0 as usize].c_decl = Some(decl);
        let dest = (vret != Ty::Unit).then(|| self.temp(vret));
        self.call(
            vir::Callee::Extern(id),
            cargs,
            dest.map(Place::local),
            false,
        );
        // Before any drop or other call of the statement: `lastOsError()` reads this. Only for a
        // declaration that asks: it is a call and a store per C call, about 9% of a query that
        // reads a hundred rows from SQLite, whose failures come back as results.
        if c.errno {
            self.capture_errno(&c.library);
        }
        // After `errno` is read: the last leave of a closed handle runs its release, C code.
        self.leave_handles(&handles);
        for (place, t) in written {
            self.view_flush(Operand::Copy(place), t, ViewFlush::Kept);
        }
        let Some(d) = dest else {
            return unit();
        };
        // The result as this declaration types it.
        let mut result = Operand::Copy(Place::local(d));
        if vret != cret {
            result = self.rvalue_temp(cret, Rvalue::Cast(result, cret));
        }
        let result = self.c_result(&symbol, c.ret, result);
        // A `@repr("transparent")` struct is built around what C returns (`collect::c_sig`).
        self.wrap_transparent(result, ret)
    }

    /// What C function `symbol` returned (`result`, of its C type `ret`) as Velt's value of it.
    pub(super) fn c_result(&mut self, symbol: &str, ret: CTy, result: Operand) -> Operand {
        let wasm = wasm32(&self.cx.target);
        match ret {
            // The pointer word is `Ptr<T>` and `Ptr<T> | null` as they are (#3094).
            CTy::Ptr { nullable } => {
                if !nullable {
                    // C has no non-null pointer type, so the header check can't see this: a NULL
                    // where the declaration says `Ptr<T>` stops the program here, not where the
                    // pointer is used (where it would read as `null`).
                    let name = base_symbol(symbol);
                    self.stop_if_null(result.clone(), &format!(
                        "C function `{name}` returned NULL, but its declaration's result is `Ptr<T>`: declare it `Ptr<T> | null`"
                    ));
                }
                result
            }
            t if narrow(t, wasm) => {
                // `size_t`/`ssize_t` are 32 bits on wasm32; Velt's `usize`/`isize` are 64.
                let wide = c_vir(t, false);
                self.rvalue_temp(wide, Rvalue::Cast(result, wide))
            }
            _ => result,
        }
    }

    /// The error for C declaration `def` (at `at`) of `link` (`shown`, C signature `sig`), whose
    /// symbol another declaration or the compiler's runtime calls with another C signature:
    /// once per declaration, naming the other one and what differs.
    pub(super) fn c_clash(
        &mut self,
        def: DefId,
        (link, shown, sig): (&str, &str, &CSig),
        at: velt_common::Span,
    ) {
        if !self.cx.c_clashes_reported.insert(def) {
            return;
        }
        let (other, note) = match self.cx.c_symbols.get(link) {
            Some(o) => (format!("`{}` at {}", o.shown, o.at), sig.difference(&o.sig)),
            None => {
                let there = self.cx.extern_signature(link).is_some_and(|(_, _, v)| v);
                return self
                    .cx
                    .runtime_c_clash(link, (shown, at, sig.variadic), there);
            }
        };
        self.cx.c_clashes.push(
            velt_common::Diagnostic::error(
                format!("C function `{link}` has two signatures: `{shown}` here, and {other}"),
                at,
            )
            .with_note(note),
        );
    }

    /// What a variadic argument of type `t` crosses as (sema allowed only these).
    fn vararg_cty(&mut self, t: TyId) -> CTy {
        let t = self.sub(t);
        match self.cx.kind(t) {
            TyKind::Int(i) => CTy::Int(i),
            TyKind::Float(hir::FloatTy::F32) => CTy::F32,
            TyKind::Float(_) => CTy::F64,
            TyKind::Bool => CTy::Bool,
            TyKind::Option(inner, _) if matches!(self.cx.kind(inner), TyKind::Never) => CTy::Null,
            TyKind::Option(..) => CTy::Ptr { nullable: true },
            // A C struct by value (c_struct_call.rs passes it as the variadic convention does).
            _ if self.cx.c_struct(t) => CTy::Struct,
            _ => CTy::Ptr { nullable: false },
        }
    }

    /// Can this target call the C function of `library` declared at `span`? Every native target
    /// can. On `wasm32-wasip1` only std can, and only the C library `c` (wasi-libc, linked into
    /// every program): a package's declarations can't be checked against WASI's headers yet.
    pub(super) fn c_callable(&self, span: velt_common::Span, library: &str) -> bool {
        if c_abi::native(&self.cx.target) {
            return true;
        }
        wasi(&self.cx.target)
            && library == "c"
            && self.cx.locs.as_ref().is_some_and(|m| m.is_std(span))
    }

    /// Does a JS host's module link the function `symbol` of `library` that std declares at
    /// `span`? It has no C library that reaches an OS, but links wasi-libc's `libc.a` for its
    /// allocator and its `memcpy`, `memmove` and `memset`, which import nothing. A package's never.
    pub(super) fn js_host_links(
        &self,
        span: velt_common::Span,
        library: &str,
        symbol: &str,
    ) -> bool {
        let base = symbol.split('$').next().unwrap_or(symbol);
        super::host::js_host(&self.cx.target)
            && library == "c"
            && self.cx.locs.as_ref().is_some_and(|m| m.is_std(span))
            && JS_HOST_C.contains(&base)
    }

    /// A read of the C constant `d` of type `ty` (`declare c const`): its value for this target,
    /// which C headers gave. A target without C headers can't read one: an error once lowering
    /// is done (extern_args.rs `unavailable_diagnostics`).
    pub(super) fn c_const(&mut self, d: DefId, c: hir::CConst, ty: TyId) -> Operand {
        let t = self.sub(ty);
        let vt = self.cx.ty(t);
        match c.value {
            None => {
                self.cx
                    .unavailable
                    .push((d, self.cx.cur_def, self.cx.user_site));
                match vt {
                    Ty::Unit => unit(),
                    vt => Operand::Copy(Place::local(self.temp(vt))),
                }
            }
            Some(hir::CValue::Int(v)) => cint(v, vt),
            Some(hir::CValue::Float(v)) => Operand::Const(vir::Const::Float(v), vt),
            Some(hir::CValue::Bool(v)) => Operand::Const(vir::Const::Bool(v), vt),
            // The pointer word itself (#3094). A `Ptr<T>` constant is never 0: veltc refuses one
            // whose header value is `NULL` (it would read as `null`).
            Some(hir::CValue::Address(a)) => {
                if a == 0 && matches!(c.ty, CTy::Ptr { nullable: false }) {
                    ice("a `Ptr<T>` C constant whose value is NULL");
                }
                cint(i128::from(a), Ty::Ptr)
            }
        }
    }

    /// The definition of std hook `qualified`.
    pub(super) fn ffi_hook(&mut self, qualified: &'static str) -> DefId {
        crate::lower::record::answer("ffi_hook", qualified, |_| {
            let known = self.cx.ffi_hooks.get(qualified).copied();
            let d = known.unwrap_or_else(|| self.cx.std_hook(qualified));
            self.cx.ffi_hooks.insert(qualified, d);
            d
        })
    }
}

/// The functions of wasi-libc std may call on a JS host: those that import nothing from WASI.
const JS_HOST_C: &[&str] = &[
    "malloc",
    "calloc",
    "realloc",
    "aligned_alloc",
    "free",
    "memcpy",
    "memmove",
    "memset",
];

/// `wasm32-wasip1` (`wasm32-wasi` is its older name, `wasm32-unknown-wasip1` its full triple):
/// WebAssembly with wasi-libc.
pub(super) fn wasi(target: &str) -> bool {
    matches!(
        target.trim(),
        "wasm32-wasip1" | "wasm32-wasi" | "wasm32-unknown-wasip1"
    )
}

/// A 32-bit WebAssembly target, where C's `size_t` and pointers are 32 bits.
pub(super) fn wasm32(target: &str) -> bool {
    target.trim().starts_with("wasm32")
}

/// Does `t` cross as a narrower integer than Velt's (`usize`/`isize` as 32 bits on wasm32)?
pub(super) fn narrow(t: CTy, wasm32: bool) -> bool {
    wasm32 && matches!(t, CTy::Int(IntTy::USize | IntTy::ISize))
}

/// The VIR type a C type `t` crosses as; on wasm32 (`wasm32`), `usize`/`isize` are C's 32-bit `size_t`
/// and `ssize_t`.
pub(super) fn c_vir(t: CTy, wasm32: bool) -> Ty {
    match t {
        CTy::Int(IntTy::USize) if wasm32 => Ty::U32,
        CTy::Int(IntTy::ISize) if wasm32 => Ty::I32,
        CTy::Int(i) => match i {
            IntTy::I8 => Ty::I8,
            IntTy::I16 => Ty::I16,
            IntTy::I32 => Ty::I32,
            IntTy::I64 | IntTy::ISize => Ty::I64,
            IntTy::U8 => Ty::U8,
            IntTy::U16 => Ty::U16,
            IntTy::U32 => Ty::U32,
            IntTy::U64 | IntTy::USize => Ty::U64,
        },
        CTy::F32 => Ty::F32,
        CTy::F64 => Ty::F64,
        CTy::Bool => Ty::Bool,
        CTy::Ptr { .. }
        | CTy::Null
        | CTy::StrBytes
        | CTy::Buf { .. }
        | CTy::CString
        | CTy::Out
        | CTy::Ref { .. } => Ty::Ptr,
        // Expanded at the call (c_struct_call.rs): no one VIR type.
        CTy::Void | CTy::Struct => Ty::Unit,
    }
}

/// What a C type is to the C calling convention (c-ffi.md "One C function, several
/// declarations"): two declarations of one symbol whose parameters and results are of one class
/// each pass the same C signature, whatever Velt types they name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CClass {
    /// A pointer of any kind, `size_t` or `ssize_t`: one register class and width on every
    /// target Velt compiles for.
    Word,
    /// Any other integer, by width and signedness (a caller extends a narrow one by its sign).
    Int(IntTy),
    F32,
    F64,
    /// `_Bool`.
    Bool,
    /// A C struct by value.
    Struct,
    Void,
}

/// The class of C type `t`.
fn class(t: CTy) -> CClass {
    match t {
        CTy::Int(IntTy::USize | IntTy::ISize)
        | CTy::Ptr { .. }
        | CTy::Null
        | CTy::StrBytes
        | CTy::Buf { .. }
        | CTy::CString
        | CTy::Out
        | CTy::Ref { .. } => CClass::Word,
        CTy::Int(i) => CClass::Int(i),
        CTy::F32 => CClass::F32,
        CTy::F64 => CClass::F64,
        CTy::Bool => CClass::Bool,
        CTy::Struct => CClass::Struct,
        CTy::Void => CClass::Void,
    }
}

/// A declaration's C signature, by class: what two declarations of one symbol must agree on.
#[derive(Clone, Debug)]
pub(crate) struct CSig {
    params: Vec<CClass>,
    ret: CClass,
    variadic: bool,
    /// The Velt types it names (`c_name`), for messages.
    names: Vec<&'static str>,
    ret_name: &'static str,
}

impl Cx<'_> {
    /// Notes C declaration `def` as a call of it does (keep/take.rs); `None` when another declaration
    /// of its symbol has another signature, for the call to report.
    pub(super) fn note_c_fn(&mut self, def: DefId) -> Option<()> {
        let hir::Def::ExternFn(x) = self.hir.def(def) else {
            return None;
        };
        let c = x.c.as_ref()?;
        let (link, sig) = (base_symbol(&x.symbol), CSig::of(c));
        if let Some(o) = self.c_symbols.get(link) {
            return o.sig.same(&sig).then_some(());
        }
        let at = self
            .locs
            .as_ref()
            .and_then(|m| m.loc(x.span).map(|l| m.describe(l)));
        let decl = CDecl {
            span: x.span,
            at: at.unwrap_or_default(),
            shown: shown_signature(&x.symbol, c),
            sig,
        };
        self.c_symbols.insert(link.to_string(), decl);
        Some(())
    }

    /// The program's C function `symbol`, declared as `shown` at `at` (`variadic` or not), has
    /// another signature than the compiler's own calls of it (the runtime's),
    /// which are `there_variadic` or not: an error at the declaration, once, whichever comes
    /// first.
    pub(super) fn runtime_c_clash(
        &mut self,
        symbol: &str,
        (shown, at, variadic): (&str, velt_common::Span, bool),
        there_variadic: bool,
    ) {
        let kind = match (variadic == there_variadic, there_variadic) {
            (true, _) => "",
            (false, true) => "variadic ",
            (false, false) => "non-variadic ",
        };
        let message = format!(
            "C function `{symbol}` has two signatures: `{shown}` here, and the {kind}signature the compiler's runtime calls it with"
        );
        if self.c_clashes.iter().any(|d| d.message == message) {
            return;
        }
        let why = "the compiler's runtime calls this C function itself, with the C types of its own declaration";
        let note = match (variadic, there_variadic) {
            (true, false) => format!("it is variadic here and not there: {why}"),
            (false, true) => format!("it is not variadic here and variadic there: {why}"),
            _ => why.to_string(),
        };
        self.c_clashes
            .push(velt_common::Diagnostic::error(message, at).with_note(note));
    }

    /// The program declared `symbol` as a C function (c_call.rs) before the compiler's own call
    /// of it with another signature (`variadic` or not): [`Self::runtime_c_clash`], if so.
    pub(super) fn c_declared_clash(&mut self, symbol: &str, variadic: bool) -> bool {
        let Some(c) = self.c_symbols.get(symbol) else {
            return false;
        };
        let (shown, at, here) = (c.shown.clone(), c.span, c.sig.variadic);
        self.runtime_c_clash(symbol, (&shown, at, here), variadic);
        true
    }
}

impl CSig {
    pub(super) fn of(c: &hir::CImport) -> CSig {
        CSig {
            params: c.params.iter().map(|t| class(*t)).collect(),
            ret: class(c.ret),
            variadic: c.variadic,
            names: c.params.iter().map(|t| c_name(*t)).collect(),
            ret_name: c_name(c.ret),
        }
    }

    /// Whether `self` and `other` pass the same C signature.
    fn same(&self, other: &CSig) -> bool {
        self.params == other.params && self.ret == other.ret && self.variadic == other.variadic
    }

    /// What differs between this signature (here) and `other` (there), for the error's note.
    fn difference(&self, other: &CSig) -> String {
        const RULE: &str = "two declarations of one C function must pass the same C types: every pointer, `usize` and `isize` is one machine word, any other integer keeps its width and sign";
        let what = if self.params.len() != other.params.len() {
            format!(
                "it takes {} parameters here and {} there",
                self.params.len(),
                other.params.len()
            )
        } else if self.variadic != other.variadic {
            let (a, b) = if self.variadic {
                ("", " not")
            } else {
                (" not", "")
            };
            format!("it is{a} variadic here and{b} there")
        } else if let Some(k) = (0..self.params.len()).find(|&k| self.params[k] != other.params[k])
        {
            format!(
                "parameter {} is `{}` here and `{}` there",
                k + 1,
                self.names[k],
                other.names[k]
            )
        } else {
            format!(
                "the result is `{}` here and `{}` there",
                self.ret_name, other.ret_name
            )
        };
        format!("{what}: {RULE}")
    }
}

/// The type a variadic argument crossing as `t` is passed as, when C's default argument
/// promotions change it: an integer narrower than `int` and `_Bool` become an `int`, a `float`
/// a `double` (`size_t` stays itself, 32 bits on wasm32).
fn promoted(t: CTy, wasm32: bool) -> Option<Ty> {
    match c_vir(t, wasm32) {
        Ty::I8 | Ty::I16 | Ty::U8 | Ty::U16 | Ty::Bool => Some(Ty::I32),
        Ty::F32 => Some(Ty::F64),
        _ => None,
    }
}

/// How a C function's declaration reads, for messages: `abs$u8(u8): i32`.
pub(super) fn shown_signature(declared: &str, c: &hir::CImport) -> String {
    let mut ps: Vec<&str> = c.params.iter().map(|t| c_name(*t)).collect();
    if c.variadic {
        ps.push("...");
    }
    format!("{declared}({}): {}", ps.join(", "), c_name(c.ret))
}

/// A C type as the declaration spells it.
fn c_name(t: CTy) -> &'static str {
    match t {
        CTy::Int(i) => match i {
            IntTy::I8 => "i8",
            IntTy::I16 => "i16",
            IntTy::I32 => "i32",
            IntTy::I64 => "i64",
            IntTy::ISize => "isize",
            IntTy::U8 => "u8",
            IntTy::U16 => "u16",
            IntTy::U32 => "u32",
            IntTy::U64 => "u64",
            IntTy::USize => "usize",
        },
        CTy::F32 => "f32",
        CTy::F64 => "f64",
        CTy::Bool => "bool",
        CTy::Ptr { nullable: false } => "Ptr",
        CTy::Ptr { nullable: true } => "Ptr | null",
        CTy::Null => "null",
        CTy::StrBytes => "StrBytes",
        CTy::Buf { readonly: true } => "readonly array",
        CTy::Buf { readonly: false } => "array",
        CTy::CString => "CString",
        CTy::Out => "Out",
        CTy::Ref { nullable: false } => "Ref",
        CTy::Ref { nullable: true } => "Ref | null",
        CTy::Struct => "struct",
        CTy::Void => "void",
    }
}

/// The link symbol of a declaration named `declared`: without a `$suffix`, so one module can
/// declare one C function with several signatures (`objc_msgSend$rect`).
pub(super) fn base_symbol(declared: &str) -> &str {
    c_abi::base_name(declared)
}
