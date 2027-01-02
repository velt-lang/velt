//! What intrinsics do, as the scan of what code writes asks it (replaceable.rs).

use velt_sema::hir;

use super::quiet::pure_intrinsic;

/// May intrinsic `i`, which runs no code (`runs_nothing`), replace or remove an element of its
/// first argument, or give an address through which that is done? A `push` does neither, though
/// it may move the elements.
pub(super) fn changes_array(i: hir::Intrinsic) -> bool {
    use hir::Intrinsic as I;
    !pure_intrinsic(i)
        && !matches!(
            i,
            I::Share
                | I::HoldsNull
                | I::Identity
                | I::IsExactClass
                | I::NullAs
                | I::Panic
                | I::StrConcat
                | I::ArrayWithCapacity
                | I::ArrayZeroed
                | I::ArrayPush
                | I::ArrayReserve
                | I::MayAlias
                | I::StrbufPushAsciiWord
                | I::StrStoreWords
                | I::StrbufPushAsciiWords
        )
}

/// Does intrinsic `i` run no code but its own, whatever it is given?
pub(super) fn runs_nothing(i: hir::Intrinsic) -> bool {
    use hir::Intrinsic as I;
    pure_intrinsic(i)
        || matches!(
            i,
            I::Share
                | I::HoldsNull
                | I::Identity
                // Constants of the program.
                | I::StdUsed
                | I::HoldsString
                | I::OwnHashBySecret
                | I::HoldsDynamic
                // What an `any` holds: no trap, accessor or conversion is asked.
                | I::AnyTag
                | I::AnyTypeof
                | I::AnyStrictEq
                | I::FnMayThrow
                | I::AnyMethodCalled
                | I::IsExactClass
                | I::NullAs
                | I::Panic
                | I::StrConcat
                | I::ArrayWithCapacity
                | I::ArrayZeroed
                | I::ArrayPush
                | I::ArrayPop
                | I::ArraySwap
                | I::ArrayRemove
                | I::ArrayTake
                | I::ArrayTruncate
                | I::ArrayClearPair
                | I::ArraySetLen
                | I::ArrayReserve
                | I::ArrayDataPtr
                | I::MayAlias
                | I::AddressArray
                | I::StrbufPushAsciiWord
                | I::StrStoreWords
                | I::StrbufPushAsciiWords
        )
}
