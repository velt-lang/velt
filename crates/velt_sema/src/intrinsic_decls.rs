//! The compiler's intrinsics as std declares them (docs/internals/design/std-layout.md §10):
//! `std/lang/intrinsics/*.velt` writes each one as `@intrinsic export declare function
//! arraySwap<T>(xs: Mut<T[]>, i: usize, j: usize): void;` (the decorator found by its hook role,
//! `decorators::known`), and [`TABLE`] maps the declared name
//! to what the compiler does for a call. The declaration is the signature calls are checked
//! against (`body::expr::intrinsic_call`); this table holds no types. std imports the functions
//! like any other, and since `velt/lang` is internal, no program or package can.
//!
//! A declaration whose name the table lacks is an ICE-level error where it is declared; a table
//! entry without a declaration is caught by the test below, which reads std's declarations.

use crate::hir::Intrinsic;

/// What a call of a declared intrinsic is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeclaredIntrinsic {
    /// An [`Intrinsic`] call, its arguments checked against the declaration.
    Op(Intrinsic),
    /// `anyToPrimitive(value, hint, at)` in the hook `anyPrimitive`: the per-class
    /// dispatch sema writes out (`body::expr::any_prim`).
    AnyToPrimitive,
    /// `hookCall("role", args…)`: a call of the function hook `role` of velt_common's
    /// `std_hooks.rs`, its module demanded when the call is checked (`body::expr::hook_call`).
    HookCall,
    /// `speciesNew(receiver, args…)`: `new C(args…)` of the receiver's own class `C` where its
    /// constructor takes `args`, else of the receiver's static class (`body::expr::species`).
    SpeciesNew,
    /// An `@intrinsic declare function` that names none, or one outside std/lang/intrinsics: the
    /// declaration was reported, and calls of it check their arguments and are errors.
    Invalid,
}

use DeclaredIntrinsic::{AnyToPrimitive, HookCall, Op, SpeciesNew};
use Intrinsic as I;

/// Every declared intrinsic: its name in `std/lang/intrinsics` and what a call of it is.
pub(crate) const TABLE: &[(&str, DeclaredIntrinsic)] = &[
    // any.velt
    ("anyDelete", Op(I::AnyDelete)),
    // An `AnySet` of type `bool`, whether it was written, or `string`, why it was refused.
    ("anyTrySet", Op(I::AnySet)),
    ("anyPromise", Op(I::AnyPromise)),
    ("anyIsPromise", Op(I::AnyIsPromise)),
    ("anyClassText", Op(I::AnyClassText)),
    ("holdsDynamic", Op(I::HoldsDynamic)),
    ("holdsString", Op(I::HoldsString)),
    ("ownHashBySecret", Op(I::OwnHashBySecret)),
    ("anyIsList", Op(I::AnyIsList)),
    ("anyIsBuffer", Op(I::AnyIsBuffer)),
    ("anyBytes", Op(I::AnyToExact)),
    ("anyRecordSymbols", Op(I::AnyRecordSymbols)),
    ("anyProxyTarget", Op(I::AnyProxyTarget)),
    ("anyHasAccessor", Op(I::AnyHasAccessor)),
    ("anyAccessor", Op(I::AnyAccessor)),
    ("anyZeroSign", Op(I::AnyZeroSign)),
    ("anyMethodCalled", Op(I::AnyMethodCalled)),
    ("anyToPrimitive", AnyToPrimitive),
    ("anyToKept", Op(I::AnyTo)),
    ("noteStdUse", Op(I::NoteStdUse)),
    ("stdUsed", Op(I::StdUsed)),
    ("regexImages", Op(I::RegexImages)),
    // array.velt
    ("arrayByteLength", Op(I::ArrayByteLength)),
    ("arrayClearPair", Op(I::ArrayClearPair)),
    ("arrayCopyBytes", Op(I::ArrayCopyBytes)),
    ("arrayDataAddress", Op(I::ArrayDataAddress)),
    ("arrayReadAddress", Op(I::ArrayReadAddress)),
    ("arrayBytesWritten", Op(I::ArrayBytesWritten)),
    ("arrayMove", Op(I::ArrayMove)),
    ("arrayPrefetch", Op(I::ArrayPrefetch)),
    ("arrayRemove", Op(I::ArrayRemove)),
    ("arrayReserve", Op(I::ArrayReserve)),
    ("arrayRotateLeft", Op(I::ArrayRotateLeft)),
    ("arrayRotateRight", Op(I::ArrayRotateRight)),
    ("arraySetLen", Op(I::ArraySetLen)),
    ("arraySwap", Op(I::ArraySwap)),
    ("arraySwapNested", Op(I::ArraySwapNested)),
    ("arrayTake", Op(I::ArrayTake)),
    ("arrayTruncate", Op(I::ArrayTruncate)),
    ("arrayWithCapacity", Op(I::ArrayWithCapacity)),
    ("arrayZeroed", Op(I::ArrayZeroed)),
    // atomic.velt
    ("atomicAddress", Op(I::AtomicAddress)),
    ("atomicCas", Op(I::AtomicCas)),
    ("atomicCasWeak", Op(I::AtomicCasWeak)),
    ("atomicFence", Op(I::AtomicFence)),
    ("atomicLoad", Op(I::AtomicLoad)),
    ("atomicRmw", Op(I::AtomicRmw)),
    ("atomicSpinHint", Op(I::AtomicSpinHint)),
    ("atomicStore", Op(I::AtomicStore)),
    // compare.velt
    ("hash", Op(I::Hash)),
    ("hashBySecret", Op(I::HashBySecret)),
    ("includesEq", Op(I::IncludesEq)),
    ("keyEq", Op(I::KeyEq)),
    ("keyOf", Op(I::KeyOf)),
    // generator.velt
    ("asyncGeneratorDispose", Op(I::AsyncGeneratorDispose)),
    ("asyncGeneratorResume", Op(I::AsyncGeneratorResume)),
    ("asyncGeneratorReturn", Op(I::AsyncGeneratorReturn)),
    ("asyncGeneratorValue", Op(I::AsyncGeneratorValue)),
    ("generatorResume", Op(I::GeneratorResume)),
    ("generatorResumeWith", Op(I::GeneratorResumeWith)),
    ("generatorClosing", Op(I::GeneratorClosing)),
    ("generatorDispose", Op(I::GeneratorDispose)),
    ("generatorReturn", Op(I::GeneratorReturn)),
    ("generatorThrow", Op(I::GeneratorThrow)),
    ("generatorValue", Op(I::GeneratorValue)),
    // hook_call.velt
    ("hookCall", HookCall),
    // math.velt
    ("abs", Op(I::FAbs)),
    ("ceil", Op(I::Ceil)),
    ("floor", Op(I::Floor)),
    ("round", Op(I::Round)),
    ("sqrt", Op(I::Sqrt)),
    ("trunc", Op(I::Trunc)),
    // ownership.velt
    ("share", Op(I::Share)),
    ("transfer", Op(I::Transfer)),
    ("workerInstall", Op(I::WorkerInstall)),
    // reflect.velt
    ("anyReflectCount", Op(I::AnyReflectCount)),
    ("anyReflectHook", Op(I::AnyReflectHook)),
    ("anyReflectInfo", Op(I::AnyReflectInfo)),
    ("anyReflectName", Op(I::AnyReflectName)),
    ("anyReflectOptional", Op(I::AnyReflectOptional)),
    ("anyReflectValue", Op(I::AnyReflectValue)),
    ("identity", Op(I::Identity)),
    ("isTypedProxy", Op(I::IsTypedProxy)),
    ("keepsKeys", Op(I::KeepsKeys)),
    ("toAny", Op(I::ToAny)),
    // inline.velt
    // report.velt
    ("errorText", Op(I::ErrorText)),
    ("inspect", Op(I::Inspect)),
    ("inspectNested", Op(I::InspectNested)),
    ("throwLoc", Op(I::ThrowLoc)),
    ("uncaught", Op(I::Uncaught)),
    // native.velt
    ("nativeThreads", Op(I::NativeThreads)),
    // simd.velt
    ("strLoadPartialU8x16", Op(I::StrLoadPartialU8x16)),
    ("strLoadU8x16", Op(I::StrLoadU8x16)),
    // address.velt
    ("addressArray", Op(I::AddressArray)),
    ("addressArrayOwned", Op(I::AddressArrayOwned)),
    ("addressLoad", Op(I::AddressLoad)),
    ("addressStore", Op(I::AddressStore)),
    ("addressCopy", Op(I::AddressCopy)),
    ("exportedAddress", Op(I::ExportedAddress)),
    ("addressAtomicCas", Op(I::AddressAtomicCas)),
    ("addressAtomicCasWeak", Op(I::AddressAtomicCasWeak)),
    ("addressAtomicLoad", Op(I::AddressAtomicLoad)),
    ("addressAtomicRmw", Op(I::AddressAtomicRmw)),
    ("addressAtomicStore", Op(I::AddressAtomicStore)),
    ("ptrFromAddress", Op(I::PtrFromAddress)),
    ("ptrToAddress", Op(I::PtrToAddress)),
    ("ptrRead", Op(I::PtrRead)),
    ("ptrWrite", Op(I::PtrWrite)),
    ("cArrived", Op(I::CArrived)),
    // future.velt
    ("addressCall", Op(I::AddressCall)),
    ("addressCall3", Op(I::AddressCall3)),
    ("addressCallWord", Op(I::AddressCallWord)),
    ("fnAddress", Op(I::FnAddress)),
    ("futDrop", Op(I::FutDrop)),
    ("futPoll", Op(I::FutPoll)),
    ("stateDrop", Op(I::StateDrop)),
    ("statePoll", Op(I::StatePoll)),
    // unwind.velt
    ("catchUnwind", Op(I::CatchUnwind)),
    ("catchUnwindAt", Op(I::CatchUnwindAt)),
    // stack.velt
    ("frameAddress", Op(I::FrameAddress)),
    // slot.velt
    ("promiseAt", Op(I::PromiseAt)),
    ("rawAlloc", Op(I::RawAlloc)),
    ("rawFree", Op(I::RawFree)),
    ("rawRealloc", Op(I::RawRealloc)),
    ("slotPut", Op(I::SlotPut)),
    ("slotSizeOfFirst", Op(I::SlotSize)),
    ("promiseRejectsOfFirst", Op(I::PromiseRejects)),
    ("slotForget", Op(I::SlotForget)),
    ("slotStore", Op(I::SlotStore)),
    ("slotTake", Op(I::SlotTake)),
    ("slotTransfer", Op(I::SlotTransfer)),
    // string.velt
    ("strAsciiWords", Op(I::StrAsciiWords)),
    ("strBorrowedWords", Op(I::StrBorrowedWords)),
    ("strFromWords", Op(I::StrFromWords)),
    ("strStoreWords", Op(I::StrStoreWords)),
    ("strByteAt", Op(I::StrByteAt)),
    ("strByteLen", Op(I::StrByteLen)),
    ("strCharCodeAt", Op(I::StrCharCodeAt)),
    ("strDataAddress", Op(I::StrDataAddress)),
    ("strLen", Op(I::StrLen)),
    ("strWord0", Op(I::StrWord0)),
    ("strWord1", Op(I::StrWord1)),
    ("strWord2", Op(I::StrWord2)),
    ("strAt", Op(I::StrAt)),
    ("strbufPushAsciiWord", Op(I::StrbufPushAsciiWord)),
    ("strbufPushAsciiWords", Op(I::StrbufPushAsciiWords)),
    // symbol.velt
    ("symbolAddress", Op(I::SymbolAddress)),
    ("symbolAt", Op(I::SymbolAt)),
    ("symbolRegistry", Op(I::SymbolRegistry)),
    ("symbolStatic", Op(I::SymbolStatic)),
    // task.velt
    ("firstFulfilled", Op(I::PromiseAny)),
    ("spawnHandled", Op(I::SpawnHandled)),
    ("lazyPromise", Op(I::PromiseLazy)),
    ("promisesHandled", Op(I::PromisesHandled)),
    ("moduleStateUsed", Op(I::ModuleStateUsed)),
    // thread_local.velt
    ("threadLocalGet", Op(I::ThreadLocalGet)),
    ("threadLocalSet", Op(I::ThreadLocalSet)),
    // async_context.velt
    ("contextEnter", Op(I::ContextEnter)),
    ("contextFrame", Op(I::ContextFrame)),
    ("contextLeave", Op(I::ContextLeave)),
    // types.velt
    ("fnCapturesNothing", Op(I::FnCapturesNothing)),
    ("fnMayThrow", Op(I::FnMayThrow)),
    ("fieldLeftUnset", Op(I::FieldLeftUnset)),
    ("holdsNull", Op(I::HoldsNull)),
    ("isExactClass", Op(I::IsExactClass)),
    ("isObject", Op(I::IsObject)),
    ("speciesNew", SpeciesNew),
    ("mayAlias", Op(I::MayAlias)),
    ("isUnique", Op(I::IsUnique)),
    ("needsDrop", Op(I::NeedsDrop)),
    ("dropMayDispose", Op(I::DropMayDispose)),
    ("needsTransfer", Op(I::NeedsTransfer)),
    ("nullAs", Op(I::NullAs)),
    // record_view.velt
    ("recordViewDelete", Op(I::RecordViewDelete)),
    ("recordViewGet", Op(I::RecordViewGet)),
    ("recordViewHas", Op(I::RecordViewHas)),
    ("recordViewIn", Op(I::RecordViewIn)),
    ("recordViewIs", Op(I::RecordViewIs)),
    ("recordViewKeys", Op(I::RecordViewKeys)),
    ("recordViewProxy", Op(I::RecordViewProxy)),
    ("recordViewSet", Op(I::RecordViewSet)),
    ("recordViewSync", Op(I::RecordViewSync)),
    ("recordShapeKey", Op(I::RecordShapeKey)),
    ("recordShapeKeyStr", Op(I::RecordShapeKeyStr)),
    ("recordShapeLen", Op(I::RecordShapeLen)),
    ("recordShapeTag", Op(I::RecordShapeTag)),
    ("recordShapedClear", Op(I::RecordShapedClear)),
    ("recordShapedIs", Op(I::RecordShapedIs)),
    ("recordShapedOf", Op(I::RecordShapedOf)),
    ("recordShapedPut", Op(I::RecordShapedPut)),
    // weak.velt
    ("weakMapDelete", Op(I::WeakMapDelete)),
    ("weakMapDrop", Op(I::WeakMapDrop)),
    ("weakMapGet", Op(I::WeakMapGet)),
    ("weakMapHas", Op(I::WeakMapHas)),
    ("weakMapSet", Op(I::WeakMapSet)),
    ("weakMapValue", Op(I::WeakMapValue)),
    ("weakRefDeref", Op(I::WeakRefDeref)),
    ("weakRefDrop", Op(I::WeakRefDrop)),
    ("weakRefNew", Op(I::WeakRefNew)),
];

/// The intrinsic std declares as `name`.
pub(crate) fn declared(name: &str) -> Option<DeclaredIntrinsic> {
    TABLE.iter().find(|(n, _)| *n == name).map(|&(_, d)| d)
}

/// What the `@intrinsic declare function` `sig` in module `m` declares, after reporting a
/// declaration that is not allowed there or names no intrinsic.
pub(crate) fn declare(
    cx: &mut crate::ctx::Ctx,
    m: usize,
    sig: &velt_syntax::ast::FnSig,
) -> DeclaredIntrinsic {
    let name = &sig.name.name;
    if !cx.scopes[m].is_std {
        cx.error(
            velt_common::Diagnostic::error(
                format!("`@intrinsic declare function {name}` is not allowed: only the standard library declares intrinsics"),
                sig.name.span,
            )
            .with_note("an intrinsic is an operation of the compiler itself; std implements its public API with them, which is what programs and packages use"),
        );
        return DeclaredIntrinsic::Invalid;
    }
    let path = cx.modules[m].path.as_str();
    let dir = velt_common::std_module!(lang_intrinsics);
    if path != dir && !path.starts_with(velt_common::std_dir!(lang_intrinsics)) {
        cx.err(
            format!("ICE: the intrinsic `{name}` is declared outside std/lang/intrinsics"),
            sig.name.span,
        );
        return DeclaredIntrinsic::Invalid;
    }
    match declared(name) {
        Some(d) => d,
        None => {
            cx.err(
                format!("ICE: no compiler intrinsic is named `{name}`: velt_sema's intrinsic table (intrinsic_decls.rs) and std/lang/intrinsics must declare the same ones"),
                sig.name.span,
            );
            DeclaredIntrinsic::Invalid
        }
    }
}

/// The name std declares intrinsic `i` with, for messages about a call the compiler makes.
pub(crate) fn name_of(i: Intrinsic) -> Option<&'static str> {
    TABLE.iter().find(|(_, d)| *d == Op(i)).map(|&(n, _)| n)
}

/// The modes of a declared intrinsic's parameters `ps`: a parameter whose written type is
/// `Mut<T>`, `Owned<T>` or `Copied<T>` (std/lang/intrinsics/modes.velt, aliases of `T` that
/// module `m` imports from there) is a mutable borrow, taken over or copied; the others keep the
/// mode of their type (copied for numbers, `bool` and `symbol`, else borrowed).
pub(crate) fn param_modes(
    cx: &mut crate::ctx::Ctx,
    m: usize,
    sig: &velt_syntax::ast::FnSig,
    ps: &mut [crate::defs::ParamSig],
) {
    use crate::hir::PassMode;
    use velt_syntax::ast::TypeExprKind;
    for (p, written) in ps.iter_mut().zip(&sig.params) {
        let TypeExprKind::Named { path, args } = &written.ty.kind else {
            continue;
        };
        let ([name], [_]) = (path.as_slice(), args.as_slice()) else {
            continue;
        };
        let mode = match name.name.as_str() {
            "Mut" => PassMode::BorrowMut,
            "Owned" => PassMode::Owned,
            "Copied" => PassMode::Copy,
            _ => continue,
        };
        let from_modes = match cx.scopes[m].items.get(&name.name) {
            Some(&crate::ctx::Item::Alias(a)) => {
                let path = &cx.modules[cx.aliases[a as usize].module].path;
                path.starts_with(velt_common::std_dir!(lang_intrinsics))
            }
            _ => false,
        };
        if from_modes {
            p.mode = mode;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    use velt_syntax::ast::{ExprKind, ItemKind};

    use super::TABLE;

    fn std_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std")
    }

    fn velt_files(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("std is readable").flatten() {
            let path = entry.path();
            if path.is_dir() {
                velt_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "velt") {
                out.push(path);
            }
        }
    }

    /// The `@intrinsic declare function` names of every std file, by file below `std/` (the
    /// decorator by the name std imports it with: this reads source text, not a check).
    fn declarations() -> Vec<(String, String, bool)> {
        let root = std_root();
        let mut files = vec![];
        velt_files(&root, &mut files);
        let mut out = vec![];
        for path in files {
            let src = std::fs::read_to_string(&path).expect("std file is readable");
            let rel = path.strip_prefix(&root).unwrap_or(&path);
            let rel = rel.to_string_lossy().replace('\\', "/");
            let (module, diags) = velt_syntax::parse_file(velt_common::FileId(0), &src);
            let errors: Vec<_> = diags.iter().filter(|d| d.is_error()).collect();
            assert!(errors.is_empty(), "std/{rel} does not parse: {errors:?}");
            for item in &module.items {
                if let ItemKind::ExternFn(sig) = &item.kind {
                    if sig.decorators.iter().any(
                        |d| matches!(&d.expr.kind, ExprKind::Ident(id) if id.name == "intrinsic"),
                    ) {
                        out.push((rel.clone(), sig.name.name.clone(), item.exported));
                    }
                }
            }
        }
        out
    }

    /// The table and std's declarations name the same intrinsics, each once, all declared in
    /// std/lang/intrinsics and exported: a missing or an extra one fails here.
    #[test]
    fn table_matches_the_declarations() {
        let mut table = BTreeSet::new();
        for (name, _) in TABLE {
            assert!(table.insert(*name), "`{name}` is in the table twice");
        }
        let mut declared = BTreeSet::new();
        for (file, name, exported) in declarations() {
            assert!(
                file.starts_with("lang/intrinsics/"),
                "std/{file} declares the intrinsic `{name}`: intrinsics are declared in std/lang/intrinsics"
            );
            assert!(
                exported,
                "std/{file}: the intrinsic `{name}` is not exported"
            );
            assert!(
                declared.insert(name.clone()),
                "the intrinsic `{name}` is declared twice"
            );
        }
        let missing: Vec<_> = table.iter().filter(|n| !declared.contains(**n)).collect();
        let extra: Vec<_> = declared
            .iter()
            .filter(|n| !table.contains(n.as_str()))
            .collect();
        assert!(
            missing.is_empty(),
            "in velt_sema's intrinsic table but not declared in std/lang/intrinsics: {missing:?}"
        );
        assert!(
            extra.is_empty(),
            "declared in std/lang/intrinsics but not in velt_sema's intrinsic table: {extra:?}"
        );
    }

    /// Two names never mean the same operation (`name_of` gives one).
    #[test]
    fn each_operation_has_one_name() {
        for (i, (a, x)) in TABLE.iter().enumerate() {
            for (b, y) in &TABLE[i + 1..] {
                assert!(x != y, "`{a}` and `{b}` are the same intrinsic");
            }
        }
    }
}
