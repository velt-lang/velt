//! How values are passed, used and converted: the `PassMode` of a parameter, `Conversion` of an
//! object literal, the `UseMode` sema's ownership analysis gives a place read and the `ThisUse` of
//! a method.

/// Whether an `AdtLit` converts an object to another object type (hir_encodings.md "Object
/// conversions"): its fields are then each absent or a read of one source place, and a
/// source holding a typed proxy gives that proxy instead of the literal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Conversion {
    /// An ordinary literal.
    No,
    /// A conversion: a plain source is copied.
    Copy,
    /// A conversion whose copy the program could tell from the original (a later write, `===`,
    /// ...), allowed only because the program creates proxies: a plain source throws a
    /// `TypeError` instead of being copied.
    ProxyOnly,
}

/// How a method or accessor uses `this` ([`super::Program::source_members`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ThisUse {
    No,
    /// Only for fields that no type of `Program::extra_keys` has.
    KeptKeys,
    Yes,
}

/// How a place is used by the expression that reads it (sema's ownership analysis).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UseMode {
    Copy,
    /// Ownership leaves the place; lowering must not drop it at scope end (drop flags if conditional).
    Move,
    Borrow,
    BorrowMut,
}

/// How an argument is passed / a parameter is received. Decided by sema, part of the fn ABI.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PassMode {
    /// Bitwise copy (Copy types: ints, floats, bool, Copy structs).
    Copy,
    /// Callee receives a read-only pointer; caller keeps ownership. Default for non-Copy params.
    Borrow,
    /// Callee receives a mutable pointer: sema inferred that it may modify the value (a param
    /// whose contents the body mutates, a method that mutates `this`; see hir_encodings.md).
    BorrowMut,
    /// Ownership moves into the callee (callee drops it).
    Owned,
}

/// What the message of a `Panic` says failed when it is the one of an `any` converted to a union,
/// a literal or an enum type none of whose members it holds (`body/expr/dynamic_members.rs`).
pub fn failed_conversion(message: &str) -> Option<&str> {
    let text = message.strip_prefix("TypeError: ")?;
    text.contains("the value is not a").then_some(text)
}

/// What the message of a `Panic` says failed when it is a type assertion's (`x as T`). With one error
/// type for all it is an error the function throws, as every other `TypeError`.
pub fn failed_assertion(message: &str) -> Option<&str> {
    let text = message.strip_prefix("TypeError: ").unwrap_or(message);
    text.starts_with("type assertion failed").then_some(text)
}

/// What the message of a `Panic` says failed when it is the one of a check that a value is where its
/// type says it is (`FnCx::checked_present`): the missing value of a record's key, a variable a closure
/// cleared; or that of a write to an optional field the object behind an interface has no room for
/// (`fixed_shape_setter`). An error the function throws, as an assertion's is.
pub fn failed_presence(message: &str) -> Option<&str> {
    let text = message.strip_prefix("TypeError: ")?;
    let known = [
        "Cannot read properties of ",
        "Cannot set properties of ",
        "Cannot destructure ",
        "Cannot convert undefined or null",
        "undefined is not iterable",
        "the record has no value",
        "Cannot add property ",
    ];
    let named = [
        " is not a function",
        " is not iterable",
        " before this use",
        " before this return",
        " before it was assigned",
    ];
    let copied = text.contains("` was copied from a checked value, but it is ");
    let any = known.iter().any(|k| text.starts_with(k)) || named.iter().any(|k| text.ends_with(k));
    (any || copied).then_some(text)
}

/// Is a `Panic` of `args` an error that the function throws, with one error type for all: that of a
/// check of Velt's own ([`failed_conversion`], [`failed_assertion`], [`failed_presence`])?
pub fn panic_throws(args: &[super::Expr]) -> bool {
    let [e] = args else {
        return false;
    };
    let fails = |s| (failed_conversion(s).or_else(|| failed_assertion(s))).is_some();
    literal_text(e).is_some_and(fails)
        || leading_text(e).is_some_and(|s| failed_presence(s).is_some())
}

fn literal_text(e: &super::Expr) -> Option<&str> {
    match &e.kind {
        super::ExprKind::Lit(super::Lit::Str(s)) => Some(s),
        _ => None,
    }
}

/// The literal a text begins with: the text itself, or the first part of a template's.
pub fn leading_text(e: &super::Expr) -> Option<&str> {
    use super::{Callee, ExprKind, Intrinsic};
    match &e.kind {
        ExprKind::Call {
            callee: Callee::Intrinsic(Intrinsic::StrConcat),
            args,
        } => leading_text(args.first()?),
        _ => literal_text(e),
    }
}

/// The message a literal `Panic` throws as a TypeError. The live walk and
/// lowering must agree, including for conversions made after checking bodies.
pub fn panic_type_error(args: &[super::Expr], one_error: bool) -> Option<&str> {
    use super::{Expr, ExprKind, Lit};
    let [Expr {
        kind: ExprKind::Lit(Lit::Str(s)),
        ..
    }] = args
    else {
        return None;
    };
    let checked = || failed_assertion(s).or_else(|| failed_presence(s));
    failed_conversion(s).or_else(|| checked().filter(|_| one_error))
}

impl super::Expr {
    /// Is this the `Panic` of such a conversion ([`failed_conversion`])? Lowering throws it as a
    /// `TypeError` where a `catch` of the function takes one.
    pub fn fails_conversion(&self) -> bool {
        use super::{Callee, ExprKind as H, Intrinsic, Lit};
        let H::Call {
            callee: Callee::Intrinsic(Intrinsic::Panic),
            args,
        } = &self.kind
        else {
            return false;
        };
        matches!(args.as_slice(), [m] if matches!(&m.kind, H::Lit(Lit::Str(s)) if failed_conversion(s).is_some()))
    }
}
