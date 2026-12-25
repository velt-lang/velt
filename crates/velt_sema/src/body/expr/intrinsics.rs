//! Intrinsic calls. A call of a function std declares with `@intrinsic declare function`
//! (std/lang/intrinsics, `crate::intrinsic_decls`) is checked against that declaration like any
//! call and becomes the intrinsic ([`FnCx::intrinsic_call`]). The builtins that are intrinsics
//! without a declaration (`panic`, `sleep`, `xs.push`, `new Mutex`, …) have their signature here
//! ([`FnCx::intrinsic_sig`]), as a callable generic over `T = Param(0)`.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::args::Callable;
use crate::body::FnCx;
use crate::defs::ParamSig;
use crate::hir::{self, DefId, Intrinsic, PassMode, TyId, TyKind};
use crate::intrinsic_decls::DeclaredIntrinsic;

pub(super) fn param(ty: TyId, mode: PassMode, span: Span) -> ParamSig {
    ParamSig {
        name: String::new(),
        span,
        ty,
        mode,
        default: None,
    }
}

/// Parameter types and modes, result type, and whether the signature is generic over `T`
/// (promise intrinsics are also generic over the rejection type `E = Param(1)`).
type Sig = (Vec<(TyId, PassMode)>, TyId, bool);

impl FnCx<'_, '_> {
    /// A call of the declared intrinsic `d` (`decl`): its arguments checked against the
    /// declaration (explicit type arguments as for any generic function), then the intrinsic.
    #[allow(clippy::too_many_arguments)] // mirrors `fn_call`
    pub(super) fn intrinsic_call(
        &mut self,
        d: DefId,
        decl: DeclaredIntrinsic,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let i = match decl {
            DeclaredIntrinsic::Op(i) => i,
            DeclaredIntrinsic::AnyToPrimitive => return self.primitive_dispatch(args, span),
            DeclaredIntrinsic::HookCall => return self.hook_call(type_args, args, exp, span),
            DeclaredIntrinsic::SpeciesNew => return self.species_new(args, span),
            DeclaredIntrinsic::Invalid => {
                self.check_args_loose(args);
                return self.error_expr(span);
            }
        };
        let what = format!("intrinsic `{}`", self.cx.fn_info(d).name);
        self.check_unsafe_call(d, &what, span);
        if i == Intrinsic::ExportedAddress {
            return self.exported_address(args, span);
        }
        let f = self.cx.fn_info(d);
        let c = Callable {
            what,
            params: f.params.clone(),
            ret: f.ret,
            slot_names: f.generics.names.clone(),
            bounds: f.generics.bounds.clone(),
            constraints: f.generics.constraints.clone(),
            js_numbers: false,
            positions: false,
            js_api: false,
            rest: false,
            defaults: f.generics.defaults.clone(),
            consts: vec![],
        };
        let n = c.slot_names.len();
        let mut slots = vec![None; n];
        self.explicit_type_args(&mut slots, n, type_args, (&c.defaults, &c.params), span);
        let ck = self.check_call(&c, slots, args, exp, span);
        if matches!(
            i,
            Intrinsic::GeneratorResume
                | Intrinsic::GeneratorResumeWith
                | Intrinsic::GeneratorThrow
                | Intrinsic::GeneratorReturn
        ) {
            // Resuming throws what the generator's body throws (its `E`), closing what a
            // `finally` in it does.
            if let Some(&e) = ck.type_args.get(1) {
                self.throw_src(crate::defs::ThrowSrc::Direct(e, span));
            }
        }
        // A lock's callback runs here: what it throws leaves the call.
        if matches!(i, Intrinsic::MutexWith | Intrinsic::LockRead) {
            for a in &ck.args {
                if let TyKind::FnPtr { throws, .. } = *self.cx.ty.kind(a.ty) {
                    if throws != self.cx.ty.never {
                        self.throw_by_value(throws, span);
                    }
                }
            }
        }
        if matches!(
            i,
            Intrinsic::ArrayCopyBytes
                | Intrinsic::ArrayZeroed
                | Intrinsic::ArrayDataAddress
                | Intrinsic::ArrayReadAddress
                | Intrinsic::ArrayBytesWritten
                | Intrinsic::ArrayByteLength
        ) {
            if let Some(&t) = ck.type_args.first() {
                self.bytes_elem_check(i, t, span);
            }
        }
        if i == Intrinsic::FieldLeftUnset
            && !matches!(
                ck.args.first().map(|a| &a.kind),
                Some(hir::ExprKind::Field { .. })
            )
        {
            self.cx.error(Diagnostic::error(
                "`fieldLeftUnset` takes a field read (`x.f`)",
                args.first().map_or(span, |a| a.span),
            ));
            return self.error_expr(span);
        }
        let Some(mut args) = self.raw_memory_args(i, &ck.type_args, ck.args, span) else {
            return self.error_expr(span);
        };
        if i == Intrinsic::AnyTo {
            // `anyToKept(value, kept)`: the conversion takes its `any` owned, as `value as T` does.
            let value = args.remove(0);
            args.insert(0, self.share_if_place(value));
        }
        let e = self.intrinsic(i, args, ck.ret, span);
        if i == Intrinsic::SpawnHandled {
            self.spawned_promises(&e);
        }
        e
    }

    /// `exportedAddress(f)`: `f` names an `@export` function (`decorators::export`); the call
    /// is the intrinsic with the index of its `hir::CExport` as its argument, which lowering
    /// turns into the address of the C function it builds for it.
    fn exported_address(&mut self, args: &[ast::Expr], span: Span) -> hir::Expr {
        let usize_ty = self.cx.ty.intern(TyKind::Int(hir::IntTy::USize));
        let path = match args {
            [a] => crate::decorators::path_of(a).map(|p| (p, a.span)),
            _ => None,
        };
        let found = path.and_then(|(path, at)| {
            let last = path.last()?.span;
            match self.cx.lookup_path_at(self.module, &path, last) {
                Some(crate::ctx::Item::Def(d)) => {
                    let i = self.cx.c_exports.iter().position(|e| e.def == d)?;
                    Some((i, at))
                }
                _ => None,
            }
        });
        let Some((index, at)) = found else {
            let at = args.first().map_or(span, |a| a.span);
            self.cx.error(
                Diagnostic::error("`exportedAddress` takes the name of an `@export` function", at)
                    .with_note("its address is the C function's, which only an `@export(\"c_name\")` function has"),
            );
            return self.error_expr(span);
        };
        let lit = self.mk(
            hir::ExprKind::Lit(hir::Lit::Int(index as u128)),
            usize_ty,
            at,
        );
        self.intrinsic(Intrinsic::ExportedAddress, vec![lit], usize_ty, span)
    }

    /// `arrayCopyBytes<T>` writes raw bytes as `T`s (and `arrayZeroed<T>` makes `T`s of zero
    /// bytes), so `T` must be a number type or `bool`: a
    /// type that owns nothing and holds no address (for `bool`, the std caller keeps each byte 0
    /// or 1). Anything else (a string, an object, a pointer-like type to come) is an error here,
    /// not an ICE in lowering. A type parameter of a generic std function passes: sema checks the
    /// body once, and lowering checks each instance (an element that owns something is an ICE).
    /// `arrayReadAddress` takes an array of strings too, whose values are only read in place
    /// (std/lang/string/join.velt).
    fn bytes_elem_check(&mut self, i: Intrinsic, t: TyId, span: Span) {
        let ty = &self.cx.ty;
        if ty.is_bottom(t)
            || matches!(ty.kind(t), TyKind::Param(_))
            || ty.is_numeric(t)
            || ty.is_storage_float(t)
            || matches!(ty.kind(t), TyKind::Bool)
            || (i == Intrinsic::ArrayReadAddress && matches!(ty.kind(t), TyKind::Str))
        {
            return;
        }
        let shown = self.cx.display(t);
        let allowed = if i == Intrinsic::ArrayReadAddress {
            "a number type, `bool` or `string`"
        } else {
            "a number type or `bool`"
        };
        let what = match i {
            Intrinsic::ArrayBytesWritten => {
                "`arrayBytesWritten` writes back the bytes of an array of numbers"
            }
            Intrinsic::ArrayReadAddress => {
                "`arrayReadAddress` gives the address of the bytes of an array of numbers"
            }
            Intrinsic::ArrayDataAddress => {
                "`arrayDataAddress` gives the address of the bytes of an array of numbers"
            }
            Intrinsic::ArrayByteLength => {
                "`arrayByteLength` gives the byte length of an array of numbers"
            }
            Intrinsic::ArrayZeroed => "`arrayZeroed` makes an array of zero numbers",
            _ => "`arrayCopyBytes` writes bytes into an array of numbers",
        };
        self.cx.error(
            Diagnostic::error(what, span)
                .with_note(format!("its element type must be {allowed}, found {shown}")),
        );
    }

    /// `(x: T) -> C<T>`, `x` copied: the constructor of the prelude's struct `C` holding one
    /// number or `bool` (`new Atomic<T>(x)`, `new ThreadLocal<T>(x)`), whose operations are
    /// intrinsics taking the value copied too.
    pub(super) fn value_cell_ctor(&mut self, c: DefId, what: &str, span: Span) -> Callable {
        let t = self.cx.ty.param(0);
        let ret = self.cx.ty.intern(TyKind::Adt(c, vec![t]));
        Callable {
            what: what.into(),
            params: vec![param(t, PassMode::Copy, span)],
            ret,
            slot_names: vec!["T".into()],
            bounds: vec![vec![]],
            constraints: vec![],
            js_numbers: false,
            positions: false,
            js_api: false,
            rest: false,
            defaults: vec![],
            consts: vec![],
        }
    }

    /// Signature of a builtin intrinsic as a generic callable over `T = Param(0)`. A declared
    /// intrinsic has none here: its declaration is its signature.
    pub(super) fn intrinsic_sig(&mut self, i: Intrinsic, span: Span) -> Callable {
        let (params, ret, generic) = match self.m2_sig(i) {
            Some(s) => s,
            None => self.m3_sig(i),
        };
        let slot_names: Vec<String> = match (generic, i) {
            (false, _) => vec![],
            (true, Intrinsic::Spawn | Intrinsic::PromiseAll | Intrinsic::PromiseRace) => {
                vec!["T".into(), "E".into()]
            }
            (true, _) => vec!["T".into()],
        };
        Callable {
            what: format!("intrinsic `{i:?}`"),
            params: params.into_iter().map(|(t, m)| param(t, m, span)).collect(),
            ret,
            bounds: vec![vec![]; slot_names.len().max(1)],
            constraints: vec![],
            slot_names,
            js_numbers: false,
            positions: false,
            js_api: false,
            rest: false,
            defaults: vec![],
            consts: vec![],
        }
    }

    fn m2_sig(&mut self, i: Intrinsic) -> Option<Sig> {
        use Intrinsic as I;
        use PassMode::{Borrow as B, BorrowMut as M, Copy as C, Owned as O};
        let ty = &mut self.cx.ty;
        let t = ty.param(0);
        let arr = ty.array(t);
        let (str_, unit) = (ty.str_, ty.unit);
        Some(match i {
            I::SimdShuffle(simd, _) => {
                let v = ty.intern(TyKind::Simd(simd));
                (vec![(v, C), (v, C)], v, false)
            }
            I::ArrayPush => (vec![(arr, M), (t, O)], unit, true),
            I::ArrayPop => (
                vec![(arr, M)],
                ty.option_of(t, crate::hir::Nothing::Undefined),
                true,
            ),
            I::Clone => (vec![(t, B)], t, true),
            I::ToString => (vec![(t, B)], str_, true),
            I::SharedNew => {
                let s = ty.intern(TyKind::Shared(t));
                (vec![(t, O)], s, true)
            }
            I::Exit => (vec![(ty.i32, C)], ty.never, false),
            I::Panic => (vec![(str_, B)], ty.never, false),
            _ => return None,
        })
    }

    /// M3/M4 builtin intrinsics.
    fn m3_sig(&mut self, i: Intrinsic) -> Sig {
        use Intrinsic as I;
        use PassMode::{Borrow as B, Copy as C, Owned as O};
        let mutex = self.cx.mutex_ty();
        let rwlock = self.cx.rwlock_ty();
        let ty = &mut self.cx.ty;
        let (t, e) = (ty.param(0), ty.param(1));
        let (unit, i64_) = (ty.unit, ty.i64);
        let pt = ty.promise_rejecting(t, e);
        let shared = ty.intern(TyKind::Shared(t));
        match i {
            I::Spawn => (vec![(pt, O)], pt, true),
            I::Sleep => (vec![(i64_, C)], ty.promise(unit), false),
            I::YieldNow => (vec![], ty.promise(unit), false),
            I::PromiseAll => {
                let ps = ty.readonly_array(pt);
                let arr = ty.array(t);
                (vec![(ps, O)], ty.promise_rejecting(arr, e), true)
            }
            I::PromiseRace => (vec![(ty.readonly_array(pt), O)], pt, true),
            I::PerfNow => (vec![], ty.f64, false),
            I::DateNow => (vec![], i64_, false),
            I::SharedAdd => (vec![(shared, B), (t, C)], t, true),
            I::SharedGet => (vec![(shared, B)], t, true),
            I::SharedSet => (vec![(shared, B), (t, C)], unit, true),
            I::MutexNew => {
                let m = mutex.map_or(ty.error, |d| ty.intern(TyKind::Adt(d, vec![t])));
                (vec![(t, O)], m, true)
            }
            I::RwLockNew => {
                let r = rwlock.map_or(ty.error, |d| ty.intern(TyKind::Adt(d, vec![t])));
                (vec![(t, O)], r, true)
            }
            _ => match crate::intrinsic_decls::name_of(i) {
                Some(name) => unreachable!(
                    "ICE: intrinsic {i:?} is declared in std/lang/intrinsics as `{name}`: its declaration is its signature"
                ),
                None => unreachable!("ICE: intrinsic {i:?} has no builtin signature"),
            },
        }
    }
}
