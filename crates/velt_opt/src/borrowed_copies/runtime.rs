//! What the pass knows of the runtime's and std's functions, by id in one program.

use rustc_hash::FxHashSet;

use velt_vir::math::effects;
use velt_vir::vir::{Callee, ExternId, FuncId, Operand, Program};

use super::frozen_texts::Lent;
use super::read_only;
use crate::str_hooks::StrHook;

/// `velt_heap_alloc(size, align)`: fresh memory, nothing else written.
pub(super) const ALLOC: &str = "velt_heap_alloc";
/// std's `byteSlice(s, start, end, units, out)` (std/lang/string/byte_slice.velt, `@noInline`):
/// bytes of the string at `s` in `*out`, the cut of an ASCII string's `slice` (std's `sliceOf`,
/// inline) and of std's others (`views.rs`). It allocates or shares, and frees nothing.
pub(crate) const BYTE_SLICE: &str = "std/lang/string/byte_slice::byteSlice";

/// Is `symbol` std's `byteSlice` ([`BYTE_SLICE`]) or an instance of it?
pub(crate) fn byte_slices(symbol: &str) -> bool {
    let name = velt_vir::mangle::mangle(BYTE_SLICE);
    symbol
        .strip_prefix(name.as_str())
        .is_some_and(|tail| tail.is_empty() || tail.starts_with("_L"))
}

/// The runtime functions this pass knows, by id in one program.
pub(crate) struct Runtime {
    /// std's `strClone` (`crate::str_hooks`).
    pub(crate) clone: StrHook,
    /// std's `strDrop` (`crate::str_hooks`).
    pub(crate) drop: StrHook,
    pub(super) alloc: Option<ExternId>,
    /// std's `byteSlice` and its instances ([`byte_slices`]).
    pub(super) byte_slice_fns: FxHashSet<FuncId>,
    /// `slice` of a string that is not ASCII, `sliceWide(s, start, end, out)`: the `string_slice`
    /// hook (std/lang/string/positions.velt, #2816), its instances or the entry point of its
    /// object (`views.rs`).
    pub(super) slice_fns: FxHashSet<FuncId>,
    pub(super) slice_entry: Option<ExternId>,
    pub(super) read_only: FxHashSet<ExternId>,
    /// Velt functions that write nothing their callers can see (`read_only.rs`).
    pub(super) read_only_fns: FxHashSet<FuncId>,
    /// The position translation's functions (std/lang/string/positions.velt, [`translates`]),
    /// `charCodeAt` of non-ASCII text among them (#2816).
    pub(super) code_units: FxHashSet<FuncId>,
    pub(super) lent: Lent,
}

/// The name of the function of std/lang/string/positions.velt that `symbol` is (an instance
/// of), if it is one.
fn positions_item(symbol: &str) -> Option<&str> {
    let entry = velt_vir::mangle::mangle(velt_common::std_hook!(string_char_code_at));
    let item = velt_common::std_hook_name!(string_char_code_at);
    let module = entry.strip_suffix(&format!("N{}{item}", item.len()))?;
    let rest = symbol.strip_prefix(module)?.strip_prefix('N')?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let n = rest[..digits].parse::<usize>().ok()?;
    let name = rest.get(digits..digits + n)?;
    let tail = &rest[digits + n..];
    (tail.is_empty() || tail.starts_with("_L")).then_some(name)
}

/// The functions of positions.velt that cut a slice of non-ASCII text (the `string_slice` hook
/// and its noinline part), which return a string through their out-pointer.
pub(super) const SLICE_ITEMS: [&str; 2] = [velt_common::std_hook_name!(string_slice), "cutWide"];

/// Is `symbol` (an instance of) a function of std/lang/string/positions.velt that returns a
/// position, a code unit or nothing: the translation `charCodeAt` of non-ASCII text calls in
/// place of the runtime's read (#2816)? They write only the translation's per-thread cache and
/// the string's breadcrumbs, which compiled code never reads, as that runtime function did
/// (`Effects::ReadCaching`), and return no address. Not `key1`, which returns a data word, nor
/// the slice ([`slices`]).
pub(super) fn translates(symbol: &str) -> bool {
    positions_item(symbol).is_some_and(|name| name != "key1" && !SLICE_ITEMS.contains(&name))
}

/// Is `symbol` (an instance of) std's `slice` of non-ASCII text: the `string_slice` hook, or
/// the part of it that cuts, `(s, start, end, out)` both?
pub(super) fn slices(symbol: &str) -> bool {
    positions_item(symbol).is_some_and(|name| SLICE_ITEMS.contains(&name))
}

/// The symbol of the `string_slice` hook's entry point in its module's object (velt_common
/// `prebuilt.rs`).
pub(super) fn slice_entry() -> String {
    let hook = velt_common::std_hooks::find(velt_common::std_hook!(string_slice))
        .expect("ICE: the hook table lacks `string_slice`");
    velt_common::std_hooks::prebuilt::symbol(hook)
}

impl Runtime {
    pub(crate) fn find(program: &Program) -> Runtime {
        let ext = |name: &str| {
            program
                .externs
                .iter()
                .position(|e| e.symbol == name)
                .map(|i| ExternId(i as u32))
        };
        // Runtime functions that write no memory compiled code reads (`velt_vir::math`).
        let read_only: FxHashSet<ExternId> = (program.externs.iter().enumerate())
            .filter(|(_, e)| effects(&e.symbol).writes_nothing_visible())
            .map(|(i, _)| ExternId(i as u32))
            .collect();
        let code_units: FxHashSet<FuncId> = (program.funcs.iter().enumerate())
            .filter(|(_, f)| translates(&f.symbol))
            .map(|(i, _)| FuncId(i as u32))
            .collect();
        let read_only_fns = read_only::read_only_functions(program, &read_only, &code_units);
        let slice_fns = (program.funcs.iter().enumerate())
            .filter(|(_, f)| slices(&f.symbol))
            .map(|(i, _)| FuncId(i as u32))
            .collect();
        Runtime {
            clone: StrHook::clone_of(program),
            drop: StrHook::drop_of(program),
            alloc: ext(ALLOC),
            byte_slice_fns: (program.funcs.iter().enumerate())
                .filter(|(_, f)| byte_slices(&f.symbol))
                .map(|(i, _)| FuncId(i as u32))
                .collect(),
            slice_fns,
            slice_entry: ext(&slice_entry()),
            read_only_fns,
            read_only,
            code_units,
            lent: Lent::of(program),
        }
    }

    /// What the inliner's runs need (`run_frozen`): of the runtime's functions the pass knows
    /// only the clone and the drop, and of all others what their params promise.
    pub(crate) fn for_frozen(program: &Program) -> Runtime {
        Runtime {
            clone: StrHook::clone_of(program),
            drop: StrHook::drop_of(program),
            alloc: None,
            byte_slice_fns: FxHashSet::default(),
            slice_fns: FxHashSet::default(),
            slice_entry: None,
            read_only: FxHashSet::default(),
            read_only_fns: FxHashSet::default(),
            code_units: FxHashSet::default(),
            lent: Lent::of(program),
        }
    }

    pub(super) fn is(&self, callee: &Callee, id: Option<ExternId>) -> bool {
        matches!(callee, Callee::Extern(e) if Some(*e) == id)
    }

    /// When `callee` with `args` is a slice (`views.rs`): the index of its out-pointer, after
    /// the string and its positions (numbers).
    pub(super) fn slice_out(&self, callee: &Callee, args: &[Operand]) -> Option<usize> {
        let is = match callee {
            Callee::Extern(e) => Some(*e) == self.slice_entry && args.len() == 4,
            Callee::Func(f) if self.byte_slice_fns.contains(f) => args.len() == 5,
            Callee::Func(f) => self.slice_fns.contains(f) && args.len() == 4,
            Callee::Ptr(_) => false,
        };
        is.then(|| args.len() - 1)
    }

    /// Does the program have a slice to call?
    pub(super) fn has_slices(&self) -> bool {
        !self.byte_slice_fns.is_empty() || self.slice_entry.is_some() || !self.slice_fns.is_empty()
    }

    pub(super) fn reads_only(&self, callee: &Callee) -> bool {
        match callee {
            Callee::Extern(e) => self.read_only.contains(e),
            Callee::Func(f) => self.read_only_fns.contains(f),
            Callee::Ptr(_) => false,
        }
    }

    /// Does a call of `callee` keep none of its arguments once it returns: write no address it
    /// was handed anywhere and return none (`returns`: the call has a result)? The string drop,
    /// clone and byte slice (they write a string's words, not an address, through their
    /// out-pointers), a runtime function that writes no memory compiled code reads, or a Velt
    /// function that writes nothing its callers can see and returns nothing or no address
    /// (`dropped_zeros`). A result that is a pointer is the caller's to check.
    pub(crate) fn keeps_no_argument(&self, callee: &Callee, returns: bool) -> bool {
        match callee {
            Callee::Extern(e) => {
                let known = self.drop.is_extern(*e) || self.clone.is_extern(*e);
                self.read_only.contains(e) || known
            }
            Callee::Func(f) if self.byte_slice_fns.contains(f) => true,
            Callee::Func(_) if self.drop.matches(callee) || self.clone.matches(callee) => true,
            Callee::Func(f) => {
                self.read_only_fns.contains(f) && (!returns || self.returns_no_address(callee))
            }
            Callee::Ptr(_) => false,
        }
    }

    /// Does a call of `callee` return no address of its arguments as an integer: a runtime
    /// function's result (counts, positions, code units, hashes), or a position or code unit of
    /// the translation (`code_units`)?
    pub(super) fn returns_no_address(&self, callee: &Callee) -> bool {
        match callee {
            Callee::Extern(_) => true,
            Callee::Func(f) => self.code_units.contains(f),
            Callee::Ptr(_) => false,
        }
    }
}
