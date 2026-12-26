//! What the constructs live code has demand of each other.

use velt_common::std_hooks::{Construct, ConstructSet};

/// The constructs `present` demands the hooks of. The integer hooks act as one bit: a construct
/// present demands them all, so that glue, which lowering makes per type, doesn't depend on each
/// of its call sites being listed for the right construct (velt_common `hook_demand.rs`).
/// `CatchUnwind` is its own bit: it demands std's panic path, which only a program that catches
/// needs (and a source generator must not reach); so are `PowFloat`, std's `pow`, `PowInt`, its
/// integer `powI64`, `Clock`, `Weak`: it demands the weak core, which only a program with weak
/// collections needs, and which prints nothing, `Mutex`, std's inline lock, `MutexHeld`, its count
/// in a `velt dev` build (a program that prints a number must not load it), `Transfer`, std's
/// transfer map, `FnProps`, std's table of function properties, for a program that writes through
/// `any`, `NativeCallback`, velt/ffi's callback slots, `CFunction`, a thunk's wait for output,
/// `ErrorMessage`, std's `errorMessage` for the `any` glue where an error class has a `message`
/// getter, `AddedProps`, std's table of added properties, for a program that adds one,
/// `FormatHidden`, the glue's `%o` branches for a program with `%o`, and `Cycles`, std's cycle
/// collector, for a class that may hold a cycle, and `Refusals`, the error of a refused write
/// through `any`, for a program with frozen objects or keys with only a getter, and `SpreadRecord`,
/// the extra keys of an object spread into a record, for a program with both. `TextFloat` is its own too, which `Dynamic`
/// implies: a numeric key read through `any` is a float's text. A program that converts, formats or
/// prints nothing that may hold a float checks no float hook. `WriteFloat`, `console.log`'s float
/// writers, is its own too: a program that prints only floats checks no text hook; `TextFloat`
/// implies it (they also write an optional float printed alone, which its type may be).
pub(in super::super) fn demanded_for(mut present: ConstructSet) -> ConstructSet {
    // Without extra keys the spread has nothing to take.
    if present & Construct::ExtraKeys.bit() == 0 {
        present &= !Construct::SpreadRecord.bit();
    }
    let alone = Construct::CatchUnwind.bit()
        | Construct::PowFloat.bit()
        | Construct::PowInt.bit()
        | Construct::Clock.bit()
        | Construct::Weak.bit()
        | Construct::Mutex.bit()
        | Construct::MutexHeld.bit()
        | Construct::Transfer.bit()
        | Construct::FnProps.bit()
        | Construct::ErrorMessage.bit()
        | Construct::CharCode.bit()
        | Construct::DynamicNumber.bit()
        | Construct::DeepEq.bit()
        | Construct::View.bit()
        | Construct::StrOrder.bit()
        | Construct::RwLock.bit()
        | Construct::TupleView.bit()
        | Construct::NativeCallback.bit()
        | Construct::CFunction.bit()
        | Construct::FormatHidden.bit()
        | Construct::AddedProps.bit()
        | Construct::Cycles.bit()
        | Construct::ExtraKeys.bit()
        | Construct::Refusals.bit()
        | Construct::SpreadRecord.bit();
    let (text, write) = (Construct::TextFloat.bit(), Construct::WriteFloat.bit());
    let own = alone | text | write;
    let integer = match present & !own {
        0 => 0,
        _ => Construct::ALL.iter().fold(0, |set, c| set | c.bit()) & !own,
    };
    let float = match present & (text | Construct::Dynamic.bit()) {
        0 => present & write,
        _ => text | write,
    };
    integer | float | (present & alone)
}
