//! Which intrinsics may run code of the program on their arguments ([`runs_program_code`]),
//! for the analyses of what a function may replace (`stores.rs` `runs_methods`, `runs_code.rs`,
//! `let_borrow.rs`), and of what an item of a `push` may (`body/expr/push_held.rs`).
//!
//! The list is explicit, one arm per intrinsic and no wildcard, so a new intrinsic is classified
//! when it is added. A blanket rule ("any intrinsic on a value of a type parameter may run its
//! hooks") would mark the standard library's generic code as running unknown code (an array
//! `push` or element read of a `K` in a B-tree), and every caller of it as well: such a rule once
//! cost the btree benchmark 2.43%.

use crate::hir::Intrinsic as I;

/// What code of the program an intrinsic may run.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Code {
    /// The conversion hooks of an argument that may be an object (`toString`, `valueOf`,
    /// `[Symbol.toPrimitive]`, `toJSON`, the inspect hook): what they may replace is reached
    /// through the objects they run on (`let_borrow.rs` `hooks_on_the_way`).
    Hooks,
    /// Code not known where it is called: anything may be replaced.
    Calls,
    /// None. An operation on an `any` or `unknown` argument still runs its getters, proxy traps
    /// and conversions (`stores.rs` `runs_methods`).
    None,
}

/// Does intrinsic `i` take elements out of its array, or put them at another index: is an
/// element read again by its index afterwards maybe another one, or gone?
pub(crate) fn moves_elements(i: I) -> bool {
    matches!(
        i,
        I::ArrayPop
            | I::ArrayRemove
            | I::ArrayTake
            | I::ArrayTruncate
            | I::ArrayClearPair
            | I::ArraySetLen
            | I::ArraySwap
            | I::ArraySwapNested
            | I::ArrayMove
            | I::ArrayRotateLeft
            | I::ArrayRotateRight
    )
}

/// What code of the program intrinsic `i` itself may run on or through its arguments.
pub(crate) fn runs_program_code(i: I) -> Code {
    match i {
        // Conversions and loose comparisons of a value that may be an object: its `toString`,
        // `valueOf`, `[Symbol.toPrimitive]`, `toJSON` or inspect hook (`String(q)`, `${q}`,
        // `q == r`, `console.log(q)`, `util.inspect(q)`, an error's text).
        I::ToString
        | I::TemplateToString
        | I::ConcatToString
        | I::LooseEq
        | I::Print
        | I::PrintErr
        | I::Inspect
        | I::InspectNested
        | I::ErrorText
        | I::Uncaught
        => Code::Hooks,
        // Calls of code they are given or resumes of it: a callback (a lock's, `attempt`,
        // `catchUnwind`), a C function by address, a future's or state machine's poll, a
        // generator's body; and a `yield`, where the generator's consumer runs. `runs_methods`
        // (stores.rs) asks only for an argument that may hold an object, so the ones given
        // handles (`FutPoll`, `StatePoll`, the `AddressCall`s, `CatchUnwindAt`: addresses, which
        // are integers) never count. They are std's executor, waker and weak-reference glue code;
        // a program runs a future's body through an `await`, which `runs_code.rs` counts as
        // running anything.
        I::MutexWith
        | I::LockRead
        | I::CatchUnwind
        | I::CatchUnwindAt
        | I::Attempt
        | I::AddressCall
        | I::AddressCallWord
        | I::AddressCall3
        | I::FutPoll
        | I::StatePoll
        | I::Yield
        | I::GeneratorResume
        | I::GeneratorResumeWith
        | I::GeneratorThrow
        | I::GeneratorReturn
        | I::YieldDelegate
        | I::AsyncGeneratorResume
        | I::AsyncGeneratorReturn
        | I::AsyncGeneratorDispose
        | I::GeneratorDispose
        // Operations on an `any` that run what the value held does: its getters, setters,
        // methods, proxy traps, conversions and hooks.
        | I::AnyLooseEq
        | I::AnyGet
        | I::AnyIndex
        | I::AnyCall
        | I::AnyApply
        | I::AnyApplyThis
        | I::AnySet
        | I::AnySetIndex
        | I::AnyHas
        | I::AnyDelete
        | I::AnyPromise
        | I::AnyMethodCalled
        | I::AnyUnboundMethod
        | I::AnyKeys
        | I::AnyTag
        | I::AnyToNumber
        | I::AnyReflectValue
        | I::AnyReflectHook
        // A record view's reads and writes reach its source through `any`, as `AnyGet` and
        // `AnySet` do.
        | I::RecordViewGet
        | I::RecordViewIn
        | I::RecordViewSet
        | I::RecordViewDelete
        => Code::Calls,
        // No code of the program: text, numbers, arrays, strings, memory, locks, atomics, weak
        // references and a record view's mirror over the values they are given; promise and task
        // handles (a spawned task runs on its own values; an `await` is not an intrinsic);
        // drops (`DropDisposed` drops without the dispose hook); tests and reads of an `any`
        // that call no hook (`typeof`, strict equality, a checked conversion).
        I::ThrowLoc
        | I::NativeThreads
        | I::RegexImages
        | I::StrConcat
        | I::StrLen
        | I::StrByteLen
        | I::Exit
        | I::Panic
        | I::ArrayWithCapacity
        | I::ArrayZeroed
        | I::ArrayLen
        | I::SpreadLen
        | I::MayBeUndefined
        | I::ArrayPush
        | I::ArrayPop
        | I::ArraySwap
        | I::ArrayRemove
        | I::ArrayTake
        | I::ArrayTruncate
        | I::ArrayClearPair
        | I::ArrayMove
        | I::ArrayCopyBytes
        | I::ArrayDataAddress
        | I::ArrayReadAddress
        | I::ArrayBytesWritten
        | I::ArrayByteLength
        | I::ArraySetLen
        | I::ArrayReserve
        | I::ArrayPrefetch
        | I::ArrayRotateRight
        | I::ArrayRotateLeft
        | I::ArraySwapNested
        | I::Subarray
        | I::ParamOrdering
        | I::WorkerInstall
        | I::Hash
        | I::HashBySecret
        | I::KeyEq
        | I::KeyOf
        | I::IncludesEq
        | I::Same
        | I::SameValue
        | I::Clone
        | I::Share
        | I::SpreadObject
        | I::SpreadParam
        | I::KeyRead
        | I::KeyWrite
        | I::FieldAbsent
        | I::FieldPresent
        | I::Freeze
        | I::IsFrozen
        | I::IsRestWrapper
        | I::RestOf
        | I::Transfer
        | I::NeedsTransfer
        | I::NeedsDrop
        | I::DropMayDispose
        | I::GeneratorClosing
        | I::ModuleStateUsed
        | I::PromiseRejects
        | I::MayAlias
        | I::IsUnique
        | I::DropDisposed
        | I::WeakRead
        | I::HoldsNull
        | I::IsExactClass
        | I::IsObject
        | I::NullAs
        | I::Truthy
        | I::IsNull
        | I::IsNullish
        | I::MayHoldPrimitive
        | I::HoldsDynamic
        | I::HoldsString
        | I::OwnHashBySecret
        | I::HoldsDynamicOrClass
        | I::FnCapturesNothing
        | I::FnMayThrow
        | I::FieldUnset
        | I::FieldLeftUnset
        | I::FnLength
        | I::FnName
        | I::ClosureSibling(_)
        | I::InitSlots(..)
        | I::Sqrt
        | I::Floor
        | I::Ceil
        | I::Round
        | I::Trunc
        | I::FAbs
        | I::SharedNew
        | I::Spawn
        | I::SpawnHandled
        | I::Sleep
        | I::YieldNow
        | I::PromiseAll
        | I::PromiseRace
        | I::PromiseAny
        | I::SourceLocation
        | I::SymbolStatic
        | I::SymbolRegistry
        | I::SymbolAddress
        | I::SymbolAt
        | I::StrAt
        | I::PromiseWiden
        | I::PromiseSame
        | I::PromiseLazy
        | I::PromisesHandled
        | I::PerfNow
        | I::DateNow
        | I::SharedAdd
        | I::SharedGet
        | I::SharedSet
        | I::SharedRead
        | I::MutexNew
        | I::RwLockNew
        | I::AtomicLoad
        | I::AtomicStore
        | I::AtomicRmw
        | I::AtomicCas
        | I::AtomicCasWeak
        | I::AtomicFence
        | I::AtomicSpinHint
        | I::ThreadLocalGet
        | I::ThreadLocalSet
        | I::ContextFrame
        | I::ContextEnter
        | I::ContextLeave
        | I::StrCharCodeAt
        | I::AddressLoad
        | I::AddressStore
        | I::AddressArray
        | I::AddressArrayOwned
        | I::AddressAtomicLoad
        | I::AddressAtomicStore
        | I::AddressAtomicRmw
        | I::AddressAtomicCas
        | I::AddressAtomicCasWeak
        | I::PtrFromAddress
        | I::PtrToAddress
        | I::PtrRead
        | I::PtrWrite
        | I::CArrived
        | I::AtomicAddress
        | I::FutDrop
        | I::ExportedAddress
        // A C function's address; a call of one runs C, whose calls back into Velt reach no
        // module state and capture nothing (c-ffi.md "Function pointers"), as a `declare c`
        // call's do.
        | I::CFunctionOf
        | I::CFunctionCall
        | I::NativeCallbackTrampoline
        | I::NativeCallbackDrain
        | I::StateDrop
        | I::FnAddress
        | I::SlotSize
        | I::FrameAddress
        | I::SlotPut
        | I::SlotTransfer
        | I::SlotStore
        | I::SlotForget
        | I::SlotTake
        | I::PromiseAt
        | I::RawAlloc
        | I::RawFree
        | I::RawRealloc
        | I::AddressCopy
        | I::StrByteAt
        | I::StrLoadU8x16
        | I::StrLoadPartialU8x16
        | I::StrAsciiWords
        | I::StrBorrowedWords
        | I::StrFromWords
        | I::StrStoreWords
        | I::StrbufPushAsciiWords
        | I::StrbufPushAsciiWord
        | I::ArrayDataPtr
        | I::StrWord0
        | I::StrWord1
        | I::StrWord2
        | I::StrDataAddress
        | I::GeneratorValue
        | I::GeneratorEmbed
        | I::AsyncGeneratorValue
        | I::WeakMapSet
        | I::WeakMapGet
        | I::WeakMapHas
        | I::WeakMapDelete
        | I::WeakMapValue
        | I::WeakRefNew
        | I::WeakRefDeref
        | I::WeakMapDrop
        | I::WeakRefDrop
        | I::RecordViewSync
        | I::RecordViewIs
        | I::RecordViewHas
        | I::RecordViewKeys | I::RecordViewProxy
        | I::RecordShapeOf
        | I::RecordShapeLen
        | I::RecordShapeKey
        | I::RecordShapeTag
        | I::RecordShapeKeyStr
        | I::RecordShapedIs
        | I::RecordShapedOf
        | I::RecordShapedPut
        | I::RecordShapedClear
        | I::AnyTo
        | I::AnyToExact
        | I::AnyTypeof
        | I::AnyTruthy
        | I::AnyStrictEq
        | I::AnyIsPromise
        | I::AnyIsBuffer
        | I::AnyIsList
        | I::AnyRecordSymbols
        | I::AnySymbolField
        | I::AnyProxyTarget
        | I::AnyAccessor
        | I::AnyHasAccessor
        | I::AnyZeroSign
        | I::NoteStdUse
        | I::StdUsed
        | I::IsTypedProxy
        | I::KeepsKeys
        | I::KeptKey
        | I::SpreadClaims
        | I::SpreadExtra
        | I::WholeSource
        | I::Identity
        | I::ToAny
        | I::AnyReflectInfo
        | I::AnyClassText
        | I::AnyReflectCount
        | I::AnyReflectName
        | I::AnyReflectOptional
        | I::AnyIsArray
        | I::SimdShuffle(..)
        // `Object.keys` of a struct or object value in the order its literals wrote the keys:
        // read from its fields (no getter, no hook); and the order word that generated code reads
        // and writes, an integer (#1593).
        | I::KeysInOrder(_)
        | I::KeyOrderWord
        | I::KeyOrderSet
        => Code::None,
    }
}
