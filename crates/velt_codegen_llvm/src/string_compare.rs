//! std's `strCompare` (the order of strings) against a one-byte string literal (`c >= "0"`,
//! `"a" <= c`) without a call.
//!
//! Tokenizers and parsers compare single characters with literals, and each comparison would be
//! a call. When one operand of the call is, in the VIR, the address of a local built once
//! as a static one-byte ASCII literal (`{ &bytes, 1 << 32 | 1, 0 }`, rt_abi.md "Strings"), the call
//! goes to an inline helper instead: the other string's first byte decides (a one-byte string is
//! ASCII, so its byte is its UTF-16 code unit, and the lead byte of a longer UTF-8 sequence is
//! above every ASCII byte, as its code unit is), then the longer string is greater. The choice
//! is made per call site from the VIR, so a comparison of two variable strings (`sort()`) stays
//! exactly the plain call it was.

use velt_vir::vir::{
    Const, Function, Local, Operand, Place, Rvalue, Stmt, Terminator, Ty, STR_AGG,
};

use crate::strings::view;

/// `w1` of a static one-byte ASCII string: one code unit, one byte.
const ONE_BYTE_ASCII_W1: i128 = (1 << 32) | 1;

/// The mangled symbol of std's `strCompare` (`velt_vir::math::STR_COMPARE`).
fn compare_symbol() -> &'static str {
    static SYMBOL: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SYMBOL.get_or_init(|| velt_vir::mangle::mangle(velt_vir::math::STR_COMPARE))
}

/// Is `symbol` std's `strCompare`, or its entry point in the prebuilt object of its module?
fn is_compare(symbol: &str) -> bool {
    symbol == velt_vir::math::STR_COMPARE_ENTRY || symbol == compare_symbol()
}

/// The helper to call instead of std's `strCompare(args)` (the function `symbol`) in `function`,
/// with its definition, when one argument is a one-byte literal.
pub(crate) fn literal_compare(
    function: &Function,
    symbol: &str,
    params: &[Ty],
    ret: Ty,
    args: &[Operand],
) -> Option<(&'static str, String)> {
    if !is_compare(symbol) || params != [Ty::Ptr, Ty::Ptr] || ret != Ty::I32 {
        return None;
    }
    if is_one_byte_literal(function, &args[1]) {
        Some(("@velt.str_cmp_byte", helper(false)))
    } else if is_one_byte_literal(function, &args[0]) {
        Some(("@velt.str_byte_cmp", helper(true)))
    } else {
        None
    }
}

/// `velt.str_cmp_byte(s, lit)`, or with `literal_first` `velt.str_byte_cmp(lit, s)`: the
/// comparison of `s` with the one-byte `lit` (negated when the literal is the left operand). An
/// empty `s` may have no data at all (the all-zero empty string), so its first byte is read
/// from the literal instead and the result is -1 regardless.
fn helper(literal_first: bool) -> String {
    let (name, params, result) = if literal_first {
        (
            "str_byte_cmp",
            "ptr %l, ptr %s",
            "  %neg = sub i32 0, %r\n  ret i32 %neg",
        )
    } else {
        ("str_cmp_byte", "ptr %s, ptr %l", "  ret i32 %r")
    };
    format!(
        "define internal i32 @velt.{name}({params}) alwaysinline nounwind {{
{}{}  %empty = icmp eq i64 %s.len, 0
  %x.at = select i1 %empty, ptr %l.data, ptr %s.data
  %x = load i8, ptr %x.at, align 1
  %y = load i8, ptr %l.data, align 1
  %lt = icmp ult i8 %x, %y
  %ne = icmp ne i8 %x, %y
  %ord = select i1 %lt, i32 -1, i32 1
  %more = icmp ugt i64 %s.len, 1
  %tail = zext i1 %more to i32
  %first = select i1 %ne, i32 %ord, i32 %tail
  %r = select i1 %empty, i32 -1, i32 %first
{result}
}}",
        view("s"),
        view("l"),
    )
}

/// Whether `op` is `&z` (the only value of a local defined once) where `z` is written once,
/// as a whole, with the words of a static one-byte ASCII string, and its address is taken only
/// there.
fn is_one_byte_literal(function: &Function, op: &Operand) -> bool {
    let Operand::Copy(Place { local: p, proj }) = op else {
        return false;
    };
    if !proj.is_empty() {
        return false;
    }
    let [Rvalue::AddrOf(Place { local: z, proj })] = whole_writes(function, *p)[..] else {
        return false;
    };
    if !proj.is_empty() || addresses_taken(function, *z) != 1 {
        return false;
    }
    match whole_writes(function, *z)[..] {
        [Rvalue::Aggregate(agg, fields)] => {
            *agg == STR_AGG
                && matches!(
                    &fields[..],
                    [
                        _,
                        Operand::Const(Const::Int(w1), _),
                        Operand::Const(Const::ZERO, _)
                    ] if w1.get() == ONE_BYTE_ASCII_W1
                )
        }
        _ => false,
    }
}

/// The right-hand sides of every write to local `l`: empty (or not only assignments of the
/// whole local) means some write is something else.
fn whole_writes(function: &Function, l: Local) -> Vec<&Rvalue> {
    let mut out = vec![];
    for block in &function.blocks {
        for s in &block.stmts {
            match s {
                Stmt::Assign(place, rv) if place.local == l => {
                    if !place.proj.is_empty() {
                        return vec![];
                    }
                    out.push(rv);
                }
                Stmt::MemCopy { dst, .. }
                | Stmt::MemCopyDyn { dst, .. }
                | Stmt::MemSet { dst, .. }
                    if matches!(dst, Operand::Copy(p) if p.local == l) =>
                {
                    return vec![];
                }
                _ => {}
            }
        }
        if let Terminator::Call { dest: Some(d), .. } = &block.term {
            if d.local == l {
                return vec![];
            }
        }
    }
    out
}

/// How many `&l…` the function takes.
fn addresses_taken(function: &Function, l: Local) -> usize {
    function
        .blocks
        .iter()
        .flat_map(|b| &b.stmts)
        .filter(|s| matches!(s, Stmt::Assign(_, Rvalue::AddrOf(p)) if p.local == l))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_vir::vir::{BasicBlock, Linkage, LocalDecl, StaticId};

    /// `f(s)`: `z = { &static, w1, w2 }; p = &z; strCompare(s, p)` (or `(p, s)`).
    fn function(w1: i128, w2: i128, literal_first: bool) -> (Function, Vec<Operand>) {
        let local = |ty| LocalDecl::new(ty, None);
        let (s, z, p) = (Local(0), Local(1), Local(2));
        let stmts = vec![
            Stmt::Assign(
                Place::local(z),
                Rvalue::Aggregate(
                    STR_AGG,
                    vec![
                        Operand::Const(Const::Static(StaticId(0)), Ty::Ptr),
                        Operand::Const(Const::int(w1), Ty::U64),
                        Operand::Const(Const::int(w2), Ty::U64),
                    ],
                ),
            ),
            Stmt::Assign(Place::local(p), Rvalue::AddrOf(Place::local(z))),
        ];
        let f = Function {
            locals: vec![local(Ty::Ptr), local(Ty::Agg(STR_AGG)), local(Ty::Ptr)],
            blocks: vec![BasicBlock {
                stmts,
                term: Terminator::Return(Operand::Const(Const::Unit, Ty::Unit)),
            }],
            ..Function::new("f".into(), vec![Ty::Ptr], Ty::Unit, Linkage::Internal)
        };
        let (s, p) = (
            Operand::Copy(Place::local(s)),
            Operand::Copy(Place::local(p)),
        );
        let args = if literal_first {
            vec![p, s]
        } else {
            vec![s, p]
        };
        (f, args)
    }

    /// The helper for a call of `strCompare`, the same for one of its entry in the object.
    fn pick(w1: i128, w2: i128, literal_first: bool) -> Option<&'static str> {
        let (f, args) = function(w1, w2, literal_first);
        let of = |symbol: &str| {
            literal_compare(&f, symbol, &[Ty::Ptr, Ty::Ptr], Ty::I32, &args).map(|(name, _)| name)
        };
        let entry = of(velt_vir::math::STR_COMPARE_ENTRY);
        assert_eq!(of(compare_symbol()), entry);
        assert_eq!(of("velt_hook_str_compar"), None);
        entry
    }

    #[test]
    fn only_one_byte_static_literals_take_the_inline_compare() {
        assert_eq!(
            pick(ONE_BYTE_ASCII_W1, 0, false),
            Some("@velt.str_cmp_byte")
        );
        assert_eq!(pick(ONE_BYTE_ASCII_W1, 0, true), Some("@velt.str_byte_cmp"));
        // Two bytes, a non-ASCII byte count, a heap or inline form: std's function.
        assert_eq!(pick((2 << 32) | 2, 0, false), None);
        assert_eq!(pick((1 << 32) | 2, 0, false), None);
        assert_eq!(pick(ONE_BYTE_ASCII_W1, 16, false), None);
    }

    #[test]
    fn two_variable_strings_stay_a_call() {
        let (f, _) = function(ONE_BYTE_ASCII_W1, 0, false);
        let args = [
            Operand::Copy(Place::local(Local(0))),
            Operand::Copy(Place::local(Local(0))),
        ];
        let sig = [Ty::Ptr, Ty::Ptr];
        assert!(literal_compare(&f, compare_symbol(), &sig, Ty::I32, &args).is_none());
    }

    #[test]
    fn the_literal_on_the_left_negates() {
        let (_, args) = function(ONE_BYTE_ASCII_W1, 0, true);
        let (f, _) = function(ONE_BYTE_ASCII_W1, 0, true);
        let (_, def) =
            literal_compare(&f, compare_symbol(), &[Ty::Ptr, Ty::Ptr], Ty::I32, &args).unwrap();
        assert!(def.contains("@velt.str_byte_cmp(ptr %l, ptr %s)"), "{def}");
        assert!(def.contains("%neg = sub i32 0, %r"), "{def}");
        let (_, def) = literal_compare(
            &function(ONE_BYTE_ASCII_W1, 0, false).0,
            compare_symbol(),
            &[Ty::Ptr, Ty::Ptr],
            Ty::I32,
            &function(ONE_BYTE_ASCII_W1, 0, false).1,
        )
        .unwrap();
        assert!(def.contains("@velt.str_cmp_byte(ptr %s, ptr %l)"), "{def}");
        // An empty string's data pointer may be null: never loaded from unselected.
        assert!(!def.contains("load i8, ptr %s.data"), "{def}");
        assert!(
            def.contains("%x.at = select i1 %empty, ptr %l.data, ptr %s.data"),
            "{def}"
        );
        assert!(!def.contains(compare_symbol()), "{def}");
    }
}
