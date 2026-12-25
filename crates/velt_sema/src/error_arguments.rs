//! What to write for a std type whose last type argument named the errors (`Promise<T, E>`), where
//! one is still written: no type names them any more.

use velt_syntax::ast::{TypeExpr, TypeExprKind as K};

/// The note for std's type `name` written with `args`, one more than it takes: the exact type to
/// write there. `None` for any other type.
pub(crate) fn note(name: &str, args: &[TypeExpr]) -> Option<String> {
    let (kept, last) = match (name, args) {
        ("Promise" | "PromiseSettledResult" | "PromiseWithResolvers", [t, e])
        | ("Promise.withResolvers", [t, e]) => (Some(t), e),
        ("TaskScope", [e]) => (None, e),
        _ => return None,
    };
    let left = match kept {
        Some(t) => format!("{name}<{}>", written(t).unwrap_or_else(|| "T".into())),
        None => name.to_string(),
    };
    // The errors of an async function, which its clause may still name.
    let clause = written(last)
        .filter(|e| name == "Promise" && !matches!(&**e, "Error" | "any" | "unknown" | "never"));
    let or = clause.map_or(String::new(), |e| {
        format!(" (`{left} throws {e}` as the result of an async function)")
    });
    Some(format!(
        "write `{left}`{or}: every error is an `Error`, and a `catch` tests its class (`if (e instanceof MyError)`)"
    ))
}

/// `t` as it is written, for the kinds of type a promise nearly always gives.
pub(crate) fn written(t: &TypeExpr) -> Option<String> {
    let all = |ts: &[TypeExpr]| ts.iter().map(written).collect::<Option<Vec<_>>>();
    Some(match &t.kind {
        K::Named { path, args } => {
            let path: Vec<&str> = path.iter().map(|p| p.name.as_str()).collect();
            match args.is_empty() {
                true => path.join("."),
                false => format!("{}<{}>", path.join("."), all(args)?.join(", ")),
            }
        }
        K::Array(e) if matches!(e.kind, K::Union(_)) => format!("({})[]", written(e)?),
        K::Array(e) => format!("{}[]", written(e)?),
        K::Tuple { elems, .. } => format!("[{}]", all(elems)?.join(", ")),
        K::Union(ts) => all(ts)?.join(" | "),
        K::Null => "null".into(),
        K::Undefined => "undefined".into(),
        K::Void => "void".into(),
        _ => return None,
    })
}
