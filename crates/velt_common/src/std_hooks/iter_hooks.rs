//! The rows of the hook table for ES2025's iterator helpers and for loops and spreads through
//! `any` (#2197): std/lang/map/iterator_helpers.velt (`iterator_helpers_throwing.velt`,
//! `iterator_slices.velt`), whose functions sema calls for `it.map(f)` & co. on a `Map`'s or a
//! `Set`'s iterator, a generator or an `IteratorHelper` (`velt_sema` `iter_helpers.rs`), and
//! std/lang/hooks/any_walk.velt, any_values.velt and any_generators.velt, which a `for...of`, a
//! spread and an array pattern of an `any` call (`velt_sema` `for_any.rs`, `any_take.rs`). A
//! program loads their modules only where its code makes such a call (`Ctx::demand_std`). Sema
//! finds each through its row ([`helper`]), not by a name it
//! builds, so a helper renamed or changed in std fails `velt_sema`'s test of the table. Kept apart
//! from the rest of the table ([`super`]), which [`with_iter_hooks`] gives on, with these rows
//! after it, to `with_prelude_hooks!`.

use super::{hook_index as ix, Hook, HOOKS};

/// `with_prelude_hooks!` over the rows given, then these.
macro_rules! with_iter_hooks {
    ($($rows:tt)*) => {
        with_prelude_hooks! {
            $($rows)*
            // iterator_helpers.velt: the helpers of a source that throws nothing; the helper (or
            // the result) throws what the callback throws.
            /// `it.map(f)`.
            iter_map => lang_map_iterator_helpers, "iterMap", sig(<A, B, C>(move IteratorHelper(A, never), move Fn((A, f64) -> B throws C)) -> IteratorHelper(B, C));
            /// `it.filter(f)`.
            iter_filter => lang_map_iterator_helpers, "iterFilter", sig(<A, B>(move IteratorHelper(A, never), move Fn((A, f64) -> bool throws B)) -> IteratorHelper(A, B));
            /// `it.flatMap(f)`.
            iter_flat_map => lang_map_iterator_helpers, "iterFlatMap", sig(<A, B, C>(move IteratorHelper(A, never), move Fn((A, f64) -> Iterable(B, never) throws C)) -> IteratorHelper(B, C));
            /// `it.reduce(f, init)`.
            iter_reduce => lang_map_iterator_helpers, "iterReduce", sig(<A, B, C>(&mut IteratorHelper(A, never), &Fn((B, A, f64) -> B throws C), move B) -> B throws C);
            /// `it.reduce(f)`: the first value is the start (a `TypeError` where there is none).
            iter_reduce_first => lang_map_iterator_helpers, "iterReduceFirst", sig(<A, B>(&mut IteratorHelper(A, never), &Fn((A, A, f64) -> A throws B)) -> A throws union(B, TypeError));
            /// `it.some(f)`.
            iter_some => lang_map_iterator_helpers, "iterSome", sig(<A, B>(&mut IteratorHelper(A, never), &Fn((A, f64) -> bool throws B)) -> bool throws B);
            /// `it.every(f)`.
            iter_every => lang_map_iterator_helpers, "iterEvery", sig(<A, B>(&mut IteratorHelper(A, never), &Fn((A, f64) -> bool throws B)) -> bool throws B);
            /// `it.find(f)`.
            iter_find => lang_map_iterator_helpers, "iterFind", sig(<A, B>(&mut IteratorHelper(A, never), &Fn((A, f64) -> bool throws B)) -> or_undefined(A) throws B);
            /// `it.forEach(f)`.
            iter_for_each => lang_map_iterator_helpers, "iterForEach", sig(<A, B>(&mut IteratorHelper(A, never), &Fn((A, f64) -> void throws B)) -> void throws B);
            // iterator_helpers_throwing.velt: the same for a helper that throws (the `E` forms).
            /// `it.map(f)` of a helper that throws.
            iter_map_e => lang_map_iterator_helpers_throwing, "iterMapE", sig(<A, B, C>(move IteratorHelper(A, C), move Fn((A, f64) -> B throws C)) -> IteratorHelper(B, C));
            /// `it.filter(f)` of a helper that throws.
            iter_filter_e => lang_map_iterator_helpers_throwing, "iterFilterE", sig(<A, B>(move IteratorHelper(A, B), move Fn((A, f64) -> bool throws B)) -> IteratorHelper(A, B));
            /// `it.flatMap(f)` of a helper that throws.
            iter_flat_map_e => lang_map_iterator_helpers_throwing, "iterFlatMapE", sig(<A, B, C>(move IteratorHelper(A, C), move Fn((A, f64) -> Iterable(B, never) throws C)) -> IteratorHelper(B, C));
            /// `it.reduce(f, init)` of a helper that throws.
            iter_reduce_e => lang_map_iterator_helpers_throwing, "iterReduceE", sig(<A, B, C>(&mut IteratorHelper(A, C), &Fn((B, A, f64) -> B throws C), move B) -> B throws C);
            /// `it.reduce(f)` of a helper that throws.
            iter_reduce_first_e => lang_map_iterator_helpers_throwing, "iterReduceFirstE", sig(<A, B>(&mut IteratorHelper(A, B), &Fn((A, A, f64) -> A throws B)) -> A throws union(B, TypeError));
            /// `it.some(f)` of a helper that throws.
            iter_some_e => lang_map_iterator_helpers_throwing, "iterSomeE", sig(<A, B>(&mut IteratorHelper(A, B), &Fn((A, f64) -> bool throws B)) -> bool throws B);
            /// `it.every(f)` of a helper that throws.
            iter_every_e => lang_map_iterator_helpers_throwing, "iterEveryE", sig(<A, B>(&mut IteratorHelper(A, B), &Fn((A, f64) -> bool throws B)) -> bool throws B);
            /// `it.find(f)` of a helper that throws.
            iter_find_e => lang_map_iterator_helpers_throwing, "iterFindE", sig(<A, B>(&mut IteratorHelper(A, B), &Fn((A, f64) -> bool throws B)) -> or_undefined(A) throws B);
            /// `it.forEach(f)` of a helper that throws.
            iter_for_each_e => lang_map_iterator_helpers_throwing, "iterForEachE", sig(<A, B>(&mut IteratorHelper(A, B), &Fn((A, f64) -> void throws B)) -> void throws B);
            // iterator_slices.velt: `take`, `drop` and the arms of a join (`b ? m.keys() : []`).
            /// `it.take(n)`.
            iter_take => lang_map_iterator_slices, "iterTake", sig(<A>(move IteratorHelper(A, never), f64) -> IteratorHelper(A, never));
            /// `it.drop(n)`.
            iter_drop => lang_map_iterator_slices, "iterDrop", sig(<A>(move IteratorHelper(A, never), f64) -> IteratorHelper(A, never));
            /// `it.take(n)` of a helper that throws.
            iter_take_e => lang_map_iterator_slices, "iterTakeE", sig(<A, B>(move IteratorHelper(A, B), f64) -> IteratorHelper(A, B));
            /// `it.drop(n)` of a helper that throws.
            iter_drop_e => lang_map_iterator_slices, "iterDropE", sig(<A, B>(move IteratorHelper(A, B), f64) -> IteratorHelper(A, B));
            /// A map's iterator as the helper the helpers read (open: it has no `return()`).
            join_open => lang_map_iterator_slices, "joinOpen", sig(<A>(move MapIterator(A)) -> IteratorHelper(A, never));
            /// A set's iterator as a helper, as `join_open` makes a map's.
            join_open_set => lang_map_iterator_slices, "joinOpenSet", sig(<A>(move SetIterator(A)) -> IteratorHelper(A, never));
            /// A generator as the helper the helpers read (closing the helper closes it).
            open_generator => lang_map_iterator_slices, "openGenerator", sig(<A, B, C>(move Generator(A, B, C)) -> IteratorHelper(A, B));
            /// A helper that throws as a join's arm.
            join_iter => lang_map_iterator_slices, "joinIter", sig(<A, B>(move IteratorHelper(A, B)) -> IteratorHelper(A, B));
            /// An array as a join's arm.
            join_array => lang_map_iterator_slices, "joinArray", sig(<A>(move [A]) -> IteratorHelper(A, never));
            // any_walk.velt, any_values.velt, any_generators.velt: loops, spreads and patterns
            // through `any`.
            /// `for (x of v)` of an `any` `v`: the walk the loop steps (`helper`: `v` may be an
            /// `IteratorHelper`, whose class is loaded).
            any_walk => lang_hooks_any_walk, "anyWalk", sig((move any, bool, bool) -> AnyWalk);
            /// `[...v]` of an `any` `v`: an iterator's values left, as an array, or `v` itself.
            any_walk_values => lang_hooks_any_values, "anyValues", sig((move any, bool) -> any);
            /// `Array.from(v)` of an `any` `v` whose values (`any_walk_values`) are no array: an
            /// object with a `length`, else nothing (`velt_sema` `any_collect.rs`).
            any_array_like => lang_hooks_any_values, "anyArrayLike", sig((move any) -> any throws TypeError);
            /// `Object.fromEntries(v)` of an `any` `v`, from its values (`velt_sema` `any_collect.rs`).
            any_from_entries => lang_hooks_any_values, "anyFromEntries", sig((&[any]) -> any throws TypeError);
            /// `[...v]` of an `any` `v` in a program that may hold a generator as `any`: a
            /// generator's values too, from its `next()`.
            any_gen_values => lang_hooks_any_generators, "anyGenValues", sig((move any, bool) -> any);
            /// `const [a, b] = v` of an `any` `v`: the reads of the pattern's elements, one at a
            /// time from a generator (closed after the last), by index from anything else.
            any_take => lang_hooks_any_generators, "anyTake", sig((move any, usize, bool) -> AnyTake throws TypeError);
            /// `const [a, b] = v` of an `any` `v` that holds no generator: what the pattern's
            /// (here 2) elements are read from by index.
            any_elements => lang_hooks_any_elements, "anyElements", sig((move any, usize, bool) -> any throws TypeError);
            // any_generator_view.velt: a generator held as `any` where one that may throw anything
            // is expected (`velt_sema` `body/expr/dynamic_generator.rs`).
            /// What a function held as `any` returns as a `Generator<T, E>`, `E` being `any`.
            any_generator => lang_hooks_any_generator_view, "anyGenerator", sig(<A, B>(move any) -> Generator(A, B, never) throws B);
            /// The same as an `AsyncGenerator<T, E>`.
            any_async_generator => lang_hooks_any_generator_view, "anyAsyncGenerator", sig(async <A, B>(move any) -> AsyncGenerator(A, B) throws B);
            /// The same as a `Generator<T>` that throws nothing (any_generator_plain.velt).
            any_generator_plain => lang_hooks_any_generator_plain, "anyGeneratorPlain", sig(<A>(move any) -> Generator(A, never, never));
            /// As an `AsyncGenerator<T>` that throws nothing.
            any_async_generator_plain => lang_hooks_any_generator_plain, "anyAsyncGeneratorPlain", sig(async <A>(move any) -> AsyncGenerator(A, never));
        }
    };
}

/// An iterator helper's call, by the method's name and argument count (`reduce` with one
/// argument is `reduceFirst`) and whether its receiver throws: its row, `None` for a method
/// that is no helper.
pub fn helper(method: &str, args: usize, throws: bool) -> Option<&'static Hook> {
    let (plain, throwing) = match (method, args) {
        ("map", _) => (ix::iter_map, ix::iter_map_e),
        ("filter", _) => (ix::iter_filter, ix::iter_filter_e),
        ("flatMap", _) => (ix::iter_flat_map, ix::iter_flat_map_e),
        ("take", _) => (ix::iter_take, ix::iter_take_e),
        ("drop", _) => (ix::iter_drop, ix::iter_drop_e),
        ("reduce", 1) => (ix::iter_reduce_first, ix::iter_reduce_first_e),
        ("reduce", _) => (ix::iter_reduce, ix::iter_reduce_e),
        ("some", _) => (ix::iter_some, ix::iter_some_e),
        ("every", _) => (ix::iter_every, ix::iter_every_e),
        ("find", _) => (ix::iter_find, ix::iter_find_e),
        ("forEach", _) => (ix::iter_for_each, ix::iter_for_each_e),
        _ => return None,
    };
    Some(&HOOKS[if throws { throwing } else { plain }])
}
