//! Stable spellings of monomorphic types for symbols (docs/internals/design/hot-reload.md, "Stable
//! function keys"). `velt dev` matches functions across program versions by symbol, so a symbol
//! must not depend on `TyId`s, which are intern indices that shift with unrelated edits: generic
//! instances spell out their type arguments (`sum<i64>` → `_V3sum_T3i64`), glue its type
//! (`_Gdrop_5Point`).
//!
//! The spelling is injective for the types lowering sees: ADTs, interfaces and closures are named
//! by their fully qualified HIR names (unique per definition), everything else structurally
//! (`type_spelling.rs`). A long one is cut in a symbol, with a hash of the whole
//! (`mangle::type_segment`).

use rustc_hash::FxHashMap;

use velt_sema::hir::{FloatTy, IntTy, LitValue, TyId, TyKind};

use super::Cx;
use crate::mangle::{mangle, type_segment};
use crate::vir::{Function, Linkage};

impl Cx<'_> {
    /// The stable spelling of type `t`, e.g. `i64`, `Map<string, Point[]>`, `Box<i64>`
    /// (`type_spelling.rs`).
    pub(super) fn type_key(&self, t: TyId) -> String {
        self.spell_type(t)
    }

    /// Link symbol of a function instance: the mangled name, plus `_T` and the escaped,
    /// comma-separated type arguments (`_` never follows a mangled segment, so instances cannot
    /// collide with other names).
    pub(super) fn instance_symbol(&self, name: &str, targs: &[TyId]) -> String {
        let mut s = mangle(name);
        // A method of `Generator<T, E, never>` is spelled as `Generator<T, E>`'s, as before `N`.
        let targs = match targs {
            [_, _, n]
                if name.starts_with(velt_common::std_item!(prelude_iter, "Generator."))
                    && matches!(self.raw_kind(*n), TyKind::Never) =>
            {
                &targs[..2]
            }
            _ => targs,
        };
        if !targs.is_empty() {
            s.push_str("_T");
            s.push_str(&type_segment(&self.type_args_key(targs)));
        }
        s
    }

    /// Symbol suffix naming type `t`: its escaped stable spelling, or the start and a hash of a
    /// long one.
    pub(super) fn type_symbol(&self, t: TyId) -> String {
        type_segment(&self.type_key(t))
    }

    fn type_args_key(&self, targs: &[TyId]) -> String {
        targs
            .iter()
            .map(|t| self.type_key(*t))
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub(super) fn def_name(&self, d: velt_sema::hir::DefId) -> String {
        use velt_sema::hir::Def;
        match self.hir.def(d) {
            Def::Adt(a) => a.name.clone(),
            Def::Enum(e) => e.name.clone(),
            Def::Interface(i) => i.name.clone(),
            Def::Fn(f) => f.name.clone(),
            _ => format!("def{}", d.0),
        }
    }
}

/// An interface's name as a message has it: of one named by its text, the text without the digest and the
/// number that tell it from another with that text (velt_sema `iface_names`).
pub(super) fn shown_name(name: &str) -> &str {
    let digest = |tail: &str| {
        let (hex, n) = tail.split_at_checked(16)?;
        let number = n.is_empty() || n.strip_prefix('#')?.bytes().all(|b| b.is_ascii_digit());
        (hex.bytes().all(|b| b.is_ascii_hexdigit()) && number).then_some(())
    };
    match name.rsplit_once('@') {
        Some((text, tail)) if digest(tail).is_some() => text,
        _ => name,
    }
}

/// Rename repeated symbols `s` to `s$dup2`, `s$dup3`, … (lowering never spells `$dup`
/// otherwise). Two functions only share a symbol if two definitions share a qualified name; this
/// keeps symbols unique (as backends need) regardless, and `velt dev` treats such keys as
/// ambiguous.
///
/// An imported function (vir.rs invariant 11) keeps its symbol, which the object defining it
/// uses: on a clash, the program's own function is renamed.
pub(super) fn disambiguate(funcs: &mut [Function]) {
    let mut seen: FxHashMap<String, u32> = FxHashMap::default();
    for f in funcs.iter().filter(|f| f.linkage == Linkage::Import) {
        seen.insert(f.symbol.clone(), 1);
    }
    for f in funcs.iter_mut().filter(|f| f.linkage != Linkage::Import) {
        let n = seen.entry(f.symbol.clone()).or_insert(0);
        *n += 1;
        if *n > 1 {
            f.symbol = format!("{}$dup{n}", f.symbol);
        }
    }
}

pub(super) fn int_key(i: IntTy) -> &'static str {
    match i {
        IntTy::I8 => "i8",
        IntTy::I16 => "i16",
        IntTy::I32 => "i32",
        IntTy::I64 => "i64",
        IntTy::ISize => "isize",
        IntTy::U8 => "u8",
        IntTy::U16 => "u16",
        IntTy::U32 => "u32",
        IntTy::U64 => "u64",
        IntTy::USize => "usize",
    }
}

pub(super) fn lit_key(v: &LitValue) -> String {
    match v {
        LitValue::Str(s) => format!("{s:?}"),
        LitValue::Int(i, n) => format!("{n}{}", int_key(*i)),
        LitValue::Float(FloatTy::F32, bits) => format!("{bits:#x}f32"),
        LitValue::Float(FloatTy::F64, bits) => format!("{bits:#x}f64"),
        LitValue::Float(FloatTy::F16, bits) => format!("{bits:#x}f16"),
        LitValue::Float(FloatTy::BF16, bits) => format!("{bits:#x}bf16"),
        LitValue::Bool(b) => b.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vir::Ty;

    #[test]
    fn a_message_has_an_interface_s_text_alone() {
        for (name, shown) in [
            ("<T>(T) => T@0123456789abcdef", "<T>(T) => T"),
            (
                "{ on: () => void }@0123456789abcdef#12",
                "{ on: () => void }",
            ),
            ("A & B@0123456789abcde", "A & B@0123456789abcde"),
            ("A & B@0123456789abcdef#x", "A & B@0123456789abcdef#x"),
            ("shapes::Shape", "shapes::Shape"),
            ("{ \"a@b\": string }", "{ \"a@b\": string }"),
        ] {
            assert_eq!(shown_name(name), shown);
        }
    }

    #[test]
    fn imported_symbols_are_never_renamed() {
        let f = |sym: &str, linkage| Function::new(sym.into(), vec![], Ty::Unit, linkage);
        let mut funcs = vec![
            f("a", Linkage::Internal),
            f("a", Linkage::Import),
            f("b", Linkage::Internal),
            f("b", Linkage::Internal),
        ];
        disambiguate(&mut funcs);
        let symbols: Vec<&str> = funcs.iter().map(|f| f.symbol.as_str()).collect();
        assert_eq!(symbols, ["a$dup2", "a", "b", "b$dup2"]);
    }
}
