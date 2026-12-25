//! The prelude's classes that hold an iterable or iterator where one that may throw more is
//! expected (`body/expr/generator_widen.rs`).

use velt_common::std_hooks::hook_index as ix;
use velt_common::std_item;

/// Each class's qualified name, with the hook that makes one. Node has only the object it holds,
/// which is what it is as any value but the interface's (velt_vir `lower/adapters.rs`).
pub const ITERATION_WRAPPERS: [(&str, usize); 4] = [
    (
        std_item!(prelude_iter, "WidenedIterable"),
        ix::iterable_widen,
    ),
    (
        std_item!(prelude_iter, "WidenedIterator"),
        ix::iterator_widen,
    ),
    (
        std_item!(prelude_async_generator, "WidenedAsyncIterable"),
        ix::async_iterable_widen,
    ),
    (
        std_item!(prelude_async_generator, "WidenedAsyncIterator"),
        ix::async_iterator_widen,
    ),
];
