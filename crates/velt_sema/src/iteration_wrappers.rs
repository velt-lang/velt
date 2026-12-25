//! The prelude's classes that hold an iterable or iterator where one that may throw more is
//! expected (`body/expr/generator_widen.rs`).

use velt_common::std_item;

/// Their qualified names. Node has only the object one holds, which is what it is as any value but
/// the interface's (velt_vir `lower/adapters.rs`).
pub const ITERATION_WRAPPERS: [&str; 4] = [
    std_item!(prelude_iter, "WidenedIterable"),
    std_item!(prelude_iter, "WidenedIterator"),
    std_item!(prelude_async_generator, "WidenedAsyncIterable"),
    std_item!(prelude_async_generator, "WidenedAsyncIterator"),
];
