//! Which hooks lowering may call, decided by sema (#2161 step 2): the HIR constructs whose
//! lowering calls a hook ([`Construct`], listed per entry in `std_hooks.rs`'s `constructs(…)`),
//! and the set of hooks sema demanded ([`HookSet`], `hir::Program::hooks_demanded`).
//! CONTRACT FILE — changes need maintainer review (docs/internals/contracts/README.md).
//!
//! Sema (`velt_sema` `body/lazy_std/live.rs`) evaluates the constructs on *live* code, a superset
//! of the functions lowering builds (user code, and the std definitions that code reaches, that
//! lowering looks up by name, that are methods of a type in live code, or that lowering makes
//! values of), with the operand's type, and demands each hook one of whose constructs occurs; a
//! hook whose entry lists no construct is always demanded. It checks the
//! demanded hooks, and leaves the others unchecked. Lowering's builder of a hook with constructs
//! (`velt_vir` `lower/hook_calls.rs`) asserts, in release compilers too, that its entry lists the
//! construct and that sema demanded it:
//! `ICE: hook <name> reached by lowering but not demanded by sema (construct <c>)` names the
//! construct missing from the table.
//!
//! **Why a hook may have a narrow demand.** A construct in a function lowering builds is in a
//! function sema walked. A debug compiler, or `VELT_LIVE_CHECK=1`, has lowering assert that each
//! function it builds was live (`hir::Program::live`), and the goldens run such a compiler; the
//! exception a release compiler doesn't walk is in `live.rs`'s `live_defs`. Glue is lowered per
//! type, not per function: its call site's construct must be listed in the table and found on
//! the type, which the builder's assertion above checks. Today's table doesn't exercise this:
//! sema takes one construct present as all of them, so a program demands none of the integer
//! hooks or all of them (`velt_sema`'s `live_hooks` test). `console.log`'s integer writers
//! (`int_write`, `uint_write`) list `Format` alone.
//!
//! ```
//! use velt_common::std_hooks::{hook_index, Construct, HookSet, HOOKS};
//! let int_push = &HOOKS[hook_index::int_push];
//! assert!(int_push.constructs.contains(&Construct::Format));
//! let mut set = HookSet::default();
//! set.insert(hook_index::int_push);
//! assert!(set.contains(hook_index::int_push) && !set.contains(hook_index::int_text));
//! ```

/// A HIR construct whose lowering calls a hook, as sema evaluates it on live code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Construct {
    /// `ToString` / `TemplateToString` (`String(v)`, `${v}`, `v.toString()`, `"a" + v`) of a
    /// signed integer: its text alone (`template.rs` `stringify`), or appended to the
    /// template's builder.
    TextInt,
    /// The same of an unsigned integer.
    TextUint,
    /// Lowering's formatting glue for a value of a type that may print an integer (an integer, an
    /// enum's discriminant, an array's or a map's size, a class's fields, a value of a type
    /// parameter or held as `any`): `console.log` and `console.error` of it, `inspect`,
    /// `errorText`, `String()` and `${}` of a value that is no scalar, the report of it thrown
    /// and not caught, its conversion to an interface or `any`, and the `format` slot of an
    /// interface value's table. A class's table has that slot only where this is present.
    Format,
    /// A bounds-checked index of an array (`xs[i]`, an array pattern, the array intrinsics): the
    /// out-of-bounds message prints the length and the index.
    IndexCheck,
    /// A value held as `any` (`unknown`, `object`, `Function`): its table's glue writes numeric
    /// keys (`Object.keys`, `k in x`) and formats what it holds.
    Dynamic,
    /// A call of `catchUnwind` (std only, docs/internals/design/unwinding.md): every panic of the
    /// program goes through std's panic path, which raises Velt's exception when a catch is
    /// active on the thread.
    CatchUnwind,
    /// `**` on floats (`a ** b`, `a **= b`, `Math.pow`): std's `pow` (std/lang/hooks/pow.velt),
    /// which only a program that has one loads (#1676).
    PowFloat,
    /// A read of a clock (`Date.now()`, `performance.now()`): its hooks, and
    /// `velt_main` stamps `performance.now()`'s time origin first thing.
    Clock,
    /// A weak collection's operation (`WeakMap`, `WeakSet` and `WeakRef`'s intrinsics, #3145):
    /// lowering calls std's weak core (std/lang/hooks/weak.velt) for it, and for the release of
    /// the types it makes weak-capable.
    Weak,
    /// `m.with(f)` on a `Mutex`: lowering locks and unlocks it with std's inline lock
    /// (std/lang/hooks/mutex.velt) on a native target. An `RwLock`'s `write`, which lowers
    /// through the same intrinsic, marks it too and calls the runtime's lock.
    Mutex,
    /// A float to text: `ToString` / `TemplateToString` of a value that may hold one, the
    /// formatting glue of such a value (`console.log`, `inspect`, `String()` of what is no
    /// scalar), and a numeric key read through `any` or a proxy. Sema takes `Dynamic` as this
    /// too, and this as [`Construct::WriteFloat`].
    TextFloat,
    /// `console.log` and `console.error` of a float (or of a type parameter's value, which may be
    /// one): `console.log`'s float writers, which hold no other printing, so that a program that
    /// prints only floats demands none of the text hooks.
    WriteFloat,
    /// `**` on integers (`a ** b`, `a **= b` on a declared integer type): std's `powI64`
    /// (std/lang/hooks/pow_int.velt), which only a program that has one loads.
    PowInt,
    /// A construct that can start a transfer of a value to another thread (std's transfer map,
    /// std/lang/hooks/transfer.velt, #3584): `spawn` (its arguments, captures and result),
    /// sema's `Transfer` of a stored value, `slotPut` / `slotTransfer` (channels), `shared(x)`,
    /// a lock's callback (`Mutex.with`, `RwLock.read` / `write`, a shared read), and an async
    /// closure that copies its captures for each call. Without one no transfer is ever open,
    /// and lowering answers the map's other calls as outside a transfer.
    Transfer,
    /// A [`Construct::Mutex`] in a build for the `velt dev` JIT: lowering counts the `Mutex` a
    /// `with` holds for std's module lock (std/lang/hooks/mutex_held.velt, #3467), since code
    /// swapped in there can reach module state from the callback. Sema sets it for such a build
    /// only, so other builds demand nothing and count nothing.
    MutexHeld,
    /// A write through `any` (`o.k = v`, `o[k] = v` of an `any`): the properties of function
    /// values (std/lang/hooks/fn_props.velt), which a function type's `any` slots reach in such
    /// a program only (velt_vir `any_fn_props.rs`).
    FnProps,
    /// A class extending `Error` declares `get message()` (`velt_sema` `error_message.rs`): the
    /// glue of an error held as `any` reads its `message` through std's `errorMessage`. Sema
    /// sets it in such a program only.
    ErrorMessage,
    /// A code unit of a string that may not be ASCII (`strCharCodeAt`: `charCodeAt`,
    /// `codePointAt`): past its inline ASCII read, lowering calls std's translation of the
    /// position (std/lang/string/positions.velt, #2816), which only a program that reads one loads.
    CharCode,
    /// A value held as `any` (as [`Construct::Dynamic`]) that may be a string converted to a
    /// number: the `ToNumber` slot of a string's `any` table (`==` with a number, an operator on
    /// `any`, a numeric key `in` an array held as `any`), which calls std's `Number(s)`
    /// (std/lang/hooks/string_number.velt, #2196). Demanded on its own, so that a program that
    /// prints an integer and holds nothing as `any` loads none of number parsing.
    DynamicNumber,
    /// `==` or `!=` on operands that may be aggregates (a struct, a tuple, an object value, an
    /// array, a type parameter's value): lowering compares them by content, under deep
    /// equality's cycle guard (std/lang/hooks/deep_eq.velt) where a value can hold itself.
    /// `deepEqual` and `toEqual` reach the guard through std's generated code (`hookCall`).
    DeepEq,
    /// A construct that may make a view (typed proxies, record views, array views: velt_vir
    /// `any_view.rs`, `record_view.rs`, `array_view.rs`): std's table of live views
    /// (std/lang/hooks/views.velt), which a view's conversion, drop and transfer reach. Sema
    /// sets it where live code has the `Proxy` class (velt_sema `lazy_std/live.rs`), where the
    /// record conversion hooks are reached (`lazy_std/mod.rs`), and where the program's own code
    /// converts an `any` to a type that isn't a scalar or puts such a value into one
    /// (`lazy_std/live_constructs.rs` `may_view`).
    View,
    /// `<`, `<=`, `>` or `>=` on operands that may be strings (a string, a type parameter's
    /// value): std's order of strings (std/lang/hooks/str_order.velt), which only a program that
    /// compares some loads. The prelude's `compareTo` reaches it by role (`hookCall`).
    StrOrder,
    /// `new RwLock(x)` or an `RwLock`'s `read` (#2196 C3): lowering locks and unlocks it with
    /// std's code (std/lang/hooks/rw_read.velt, rw_write.velt) on a native target, and the
    /// functions that count or write the types a value in it reaches ask std's read mode
    /// (read_mode.velt). A program without one has no such types and loads none of it.
    RwLock,
    /// The program's own code converts an `any` to a type that may hold a tuple, or puts a
    /// value of such a type into an `any` (a function taking one, a class with one): lowering may
    /// make tuple views (std/lang/hooks/tuple_view.velt, velt_vir `tuple_view.rs`), which only
    /// such a program loads, so that the others keep their classes' ids.
    TupleView,
    /// `new NativeCallback<F>(closure)`: the trampoline and drain lowering builds for it call
    /// velt/ffi's callback slots (std/ffi/callback_slots.velt, velt_vir `lower/c_callback.rs`),
    /// which only such a program checks.
    NativeCallback,
    /// A function converted to a `CFunction<F>`: its thunk's wait for the program's output before
    /// an uncaught error on C's thread ends the process (std/lang/hooks/stdout.velt `awaitOutput`),
    /// which a `NativeCallback`'s trampoline makes too.
    CFunction,
    /// `%o` in live code: a `console.log` literal format string with `%o`, or std's formatting
    /// of a format string known when the program runs (`inspectNested` at `%o`'s depth). Lowering
    /// writes the format glue's `%o` branches (hidden entries, the depth limit of 4) and lays a
    /// `%o` value out with the `compact` rule only in such a program, so that the others' glue and
    /// line breaking are as without `%o` (#4584).
    FormatHidden,
    /// `Object.defineProperty` of a property an object's type doesn't declare, on a value held
    /// as `object` or `any` (#2554): std's table of added properties
    /// (std/lang/hooks/added_props.velt), which the `any` slots of object types read in such a
    /// program only (velt_vir `any_added_props.rs`). Sema sets it where it makes such a call.
    AddedProps,
    /// A class that may hold a reference cycle (#3119): live code has a class, not marked
    /// `@acyclic()`, with a field that may hold a counted value. Lowering routes the cycle-capable
    /// classes it finds through std's cycle collector (std/lang/hooks/cycles.velt) only in such a
    /// program (velt_vir `rc.rs` `release_cycle`); a program of numbers and strings never loads it.
    Cycles,
    /// A conversion of an `any` to an object type in the program's own code (#5360): std's
    /// keys of an object its type lacks (std/lang/hooks/extra_keys.velt), which the objects of
    /// the types such a conversion builds keep (velt_vir `extra_keys.rs`).
    ExtraKeys,
    /// The program's own code freezes objects or declares a key with only a getter (#6177): a write
    /// through `any` may be refused, whose `TypeError` the write site throws
    /// (velt_vir `any_set_site.rs`). Any other program's writes have no code for it.
    Refusals,
    /// An object spread into the props of an element of an automatic JSX runtime, a record (#6973), in a
    /// program with `ExtraKeys`: the keys the object's type lacks go there
    /// (std/lang/hooks/extra_into.velt).
    SpreadRecord,
}

impl Construct {
    /// Every construct, in bit order ([`ConstructSet`]).
    pub const ALL: [Construct; 32] = [
        Construct::TextInt,
        Construct::TextUint,
        Construct::Format,
        Construct::IndexCheck,
        Construct::Dynamic,
        Construct::CatchUnwind,
        Construct::PowFloat,
        Construct::Clock,
        Construct::Weak,
        Construct::Mutex,
        Construct::TextFloat,
        Construct::WriteFloat,
        Construct::PowInt,
        Construct::Transfer,
        Construct::MutexHeld,
        Construct::FnProps,
        Construct::ErrorMessage,
        Construct::CharCode,
        Construct::DynamicNumber,
        Construct::DeepEq,
        Construct::View,
        Construct::StrOrder,
        Construct::RwLock,
        Construct::TupleView,
        Construct::NativeCallback,
        Construct::CFunction,
        Construct::FormatHidden,
        Construct::AddedProps,
        Construct::Cycles,
        Construct::ExtraKeys,
        Construct::Refusals,
        Construct::SpreadRecord,
    ];

    /// The construct as the ICE names it.
    pub fn name(self) -> &'static str {
        match self {
            Construct::TextInt => "TextInt (ToString or TemplateToString of a signed integer)",
            Construct::TextUint => "TextUint (ToString or TemplateToString of an unsigned integer)",
            Construct::Format => "Format (formatting glue of a type that may print an integer)",
            Construct::IndexCheck => "IndexCheck (a bounds-checked array index)",
            Construct::Dynamic => "Dynamic (the glue of a value held as any)",
            Construct::CatchUnwind => "CatchUnwind (a call of catchUnwind)",
            Construct::PowFloat => "PowFloat (`**` on floats)",
            Construct::Clock => "Clock (a read of Date.now or performance.now)",
            Construct::Weak => "Weak (a weak collection's intrinsic)",
            Construct::Mutex => "Mutex (a Mutex's with)",
            Construct::TextFloat => "TextFloat (a float to text, or glue that may print one)",
            Construct::WriteFloat => "WriteFloat (console.log of a float)",
            Construct::PowInt => "PowInt (`**` on integers)",
            Construct::Transfer => {
                "Transfer (a construct that can start a transfer to another thread)"
            }
            Construct::MutexHeld => "MutexHeld (a Mutex's with in a velt dev build)",
            Construct::FnProps => "FnProps (a write through any: function properties)",
            Construct::ErrorMessage => "ErrorMessage (a get message() on a class extending Error)",
            Construct::CharCode => "CharCode (strCharCodeAt: a code unit of a string)",
            Construct::DynamicNumber => "DynamicNumber (Number(s) of a string held as any)",
            Construct::DeepEq => "DeepEq (== on operands that may be aggregates)",
            Construct::View => "View (a construct that may make a view)",
            Construct::StrOrder => "StrOrder (an ordering of operands that may be strings)",
            Construct::RwLock => "RwLock (new RwLock or an RwLock's read)",
            Construct::TupleView => {
                "TupleView (an any converted to or from a type holding a tuple)"
            }
            Construct::NativeCallback => "NativeCallback (new NativeCallback<F>)",
            Construct::CFunction => "CFunction (a function converted to a CFunction<F>)",
            Construct::FormatHidden => "FormatHidden (%o in a format string)",
            Construct::AddedProps => "AddedProps (defineProperty of a property a type lacks)",
            Construct::Cycles => "Cycles (a class whose objects may form a cycle)",
            Construct::ExtraKeys => "ExtraKeys (an any converted to an object type)",
            Construct::Refusals => "Refusals (an object or a key that refuses writes)",
            Construct::SpreadRecord => {
                "SpreadRecord (an object spread into JSX props held as a record)"
            }
        }
    }

    /// Its bit in a [`ConstructSet`].
    pub const fn bit(self) -> ConstructSet {
        1 << self as u8
    }
}

/// A set of [`Construct`]s, one bit each ([`Construct::bit`]).
pub type ConstructSet = u64;

/// The words of a [`HookSet`]: one bit per entry of [`crate::std_hooks::HOOKS`].
const WORDS: usize = crate::std_hooks::HOOKS.len().div_ceil(64);

/// A set of hooks by their index in [`crate::std_hooks::HOOKS`] (`std_hooks::hook_index::int_push`):
/// the hooks sema demanded (`hir::Program::hooks_demanded`). Testing one is one bit test.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HookSet([u64; WORDS]);

impl HookSet {
    /// Its bits, for a file only the same compiler reads ([`HookSet::from_words`]).
    pub fn words(&self) -> &[u64] {
        &self.0
    }

    /// The set with these [`HookSet::words`]; `None` for another number of them.
    pub fn from_words(words: Vec<u64>) -> Option<HookSet> {
        words.try_into().ok().map(HookSet)
    }

    /// Is every hook of this set in `other`?
    pub fn within(&self, other: &HookSet) -> bool {
        self.0.iter().zip(&other.0).all(|(a, b)| a & !b == 0)
    }

    /// Every hook: what a program checked with every std body may call.
    pub fn all() -> HookSet {
        let mut s = HookSet::default();
        for i in 0..crate::std_hooks::HOOKS.len() {
            s.insert(i);
        }
        s
    }

    /// The hooks lowering may call in a program whose live code has the constructs `present`:
    /// those listing one of them, and those listing none.
    pub fn demanded_by(present: ConstructSet) -> HookSet {
        let mut s = HookSet::default();
        for (i, h) in crate::std_hooks::HOOKS.iter().enumerate() {
            if h.constructs.is_empty() || h.constructs.iter().any(|c| present & c.bit() != 0) {
                s.insert(i);
            }
        }
        s
    }

    #[inline]
    pub fn insert(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }

    #[inline]
    pub fn contains(&self, i: usize) -> bool {
        self.0[i / 64] & (1 << (i % 64)) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::std_hooks::{hook_index, HOOKS};

    #[test]
    fn the_index_is_the_table_order() {
        assert_eq!(HOOKS[hook_index::int_text].name, "int_text");
        assert_eq!(HOOKS[hook_index::uint_push].name, "uint_push");
        assert_eq!(HOOKS[hook_index::array_filled].name, "array_filled");
    }

    /// A set has a bit for every construct: one more construct than a `ConstructSet` has bits
    /// would share or lose a bit.
    #[test]
    fn every_construct_has_a_bit_of_its_own() {
        let mut all: ConstructSet = 0;
        for c in Construct::ALL {
            assert_ne!(c.bit(), 0, "{} has no bit", c.name());
            assert_eq!(all & c.bit(), 0, "{} shares its bit", c.name());
            all |= c.bit();
        }
        assert_eq!(all.count_ones() as usize, Construct::ALL.len());
        assert!(Construct::ALL.len() <= ConstructSet::BITS as usize);
    }

    #[test]
    fn a_hook_without_constructs_is_always_demanded() {
        let none = HookSet::demanded_by(0);
        for (i, h) in HOOKS.iter().enumerate() {
            assert_eq!(none.contains(i), h.constructs.is_empty(), "{}", h.name);
        }
        assert_eq!(
            HookSet::demanded_by(Construct::ALL.iter().fold(0, |s, c| s | c.bit())),
            HookSet::all()
        );
    }

    #[test]
    fn the_integer_hooks_are_demanded_by_their_constructs() {
        use crate::std_hooks::hook_index::{int_push, int_text, int_write};
        use crate::std_hooks::hook_index::{uint_push, uint_text, uint_write};
        // Every entry of the table, and that nothing else demands these hooks.
        for (c, hooks) in [
            (Construct::TextInt, &[int_text, int_push][..]),
            (Construct::TextUint, &[uint_text, uint_push]),
            (
                Construct::Format,
                &[int_push, uint_push, int_write, uint_write],
            ),
            (Construct::IndexCheck, &[int_text, uint_text]),
            (Construct::Dynamic, &[uint_text, int_push, uint_push]),
        ] {
            let by = HookSet::demanded_by(c.bit());
            for hook in [
                int_text, uint_text, int_push, uint_push, int_write, uint_write,
            ] {
                assert_eq!(by.contains(hook), hooks.contains(&hook), "{}", c.name());
            }
        }
    }
}
