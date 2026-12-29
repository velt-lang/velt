//! Whether a type's spelling can be one of a seed's names, by how it begins. Of the types whose
//! definitions a seed mentions ([`super::wanted`]) most are others than those it names, and each
//! would be spelled whole to find that out.

use velt_sema::hir::{AdtKind, Def, TyId, TyKind};

use crate::lower::type_spelling::{field_text, option_name};
use crate::lower::Cx;

/// So deep a type's first parts are looked into.
const DEPTH: u32 = 4;

/// The names of a seed's types, sorted.
pub(super) struct Begins<'s> {
    names: Vec<&'s str>,
    /// One has a part under a label (`#0=…`), which can stand before any part.
    labels: bool,
    /// One has an object type or a union that reaches itself (`(…)@…`).
    cyclic: bool,
    unions: bool,
}

/// What a beginning says of the whole.
enum Text {
    /// What was written is whole: more may follow.
    Whole,
    /// Something else comes after what was written.
    Open,
    /// No name of the seed has such a part.
    Unnamed,
}

impl<'s> Begins<'s> {
    pub(super) fn new(names: impl Iterator<Item = &'s String>) -> Self {
        let mut names: Vec<&str> = names.map(String::as_str).collect();
        names.sort_unstable();
        let has = |part: &str| names.iter().any(|n| n.contains(part));
        Begins {
            labels: has("#0="),
            cyclic: has("@"),
            unions: has(" | "),
            names,
        }
    }

    fn one_begins(&self, text: &str) -> bool {
        let at = self.names.partition_point(|n| *n < text);
        self.names.get(at).is_some_and(|n| n.starts_with(text))
    }
}

impl Cx<'_> {
    /// [`Self::begins_a_name`] of the names `names`.
    #[cfg(test)]
    pub(in crate::lower) fn may_be_one_of(&self, t: TyId, names: &[String]) -> bool {
        self.begins_a_name(&Begins::new(names.iter()), t, &mut String::new())
    }

    /// Can one of the names `b` be the spelling of `t`?
    pub(super) fn begins_a_name(&self, b: &Begins, t: TyId, text: &mut String) -> bool {
        if b.labels {
            return true;
        }
        text.clear();
        !matches!(self.beginning(b, t, 0, text), Text::Unnamed) && b.one_begins(text)
    }

    /// Writes how the spelling of `t` begins (type_spelling.rs `Writer`) to `out`.
    fn beginning(&self, b: &Begins, t: TyId, depth: u32, out: &mut String) -> Text {
        if depth == DEPTH || self.is_ph(t) {
            return Text::Open;
        }
        // The name of a type with arguments, and the first of them.
        let args = |name: &str, ts: &[TyId], out: &mut String| {
            out.push_str(name);
            let Some(&first) = ts.first() else {
                return Text::Whole;
            };
            out.push('<');
            match self.beginning(b, first, depth + 1, out) {
                Text::Unnamed => Text::Unnamed,
                _ => Text::Open,
            }
        };
        match self.raw_kind(t) {
            TyKind::Bool => args("bool", &[], out),
            TyKind::Str => args("string", &[], out),
            TyKind::Adt(d, ts) => match self.hir.def(*d) {
                Def::Adt(a) if a.kind == AdtKind::Anon => {
                    if b.cyclic {
                        return Text::Open;
                    }
                    out.push_str("{ ");
                    let Some(f) = a.fields.first() else {
                        return Text::Open;
                    };
                    out.push_str(&field_text(f));
                    out.push_str(": ");
                    match self.beginning(b, f.ty, depth + 1, out) {
                        Text::Unnamed => Text::Unnamed,
                        _ => Text::Open,
                    }
                }
                Def::Enum(e) if e.is_union => match b.unions || b.cyclic || e.variants.len() < 2 {
                    true => Text::Open,
                    false => Text::Unnamed,
                },
                Def::Adt(a) => args(&a.name, ts, out),
                Def::Enum(e) => args(&e.name, ts, out),
                _ => Text::Open,
            },
            TyKind::Dyn(d, ts) => match self.hir.def(*d) {
                Def::Interface(i) if !i.name.contains("=>") => {
                    out.push_str("dyn ");
                    args(&i.name, ts, out)
                }
                _ => {
                    out.push_str("dyn ");
                    Text::Open
                }
            },
            TyKind::Map(k, _) => args("Map", &[*k], out),
            TyKind::Option(e, n) => args(option_name(*n), &[*e], out),
            TyKind::Result(a, _) => args("Result", &[*a], out),
            TyKind::Promise(a, _) => args("Promise", &[*a], out),
            TyKind::Shared(e) => args("shared", &[*e], out),
            TyKind::Array(e) => match self.raw_kind(*e) {
                // In parentheses.
                TyKind::FnPtr { .. } => {
                    out.push('(');
                    Text::Open
                }
                _ => match self.beginning(b, *e, depth + 1, out) {
                    Text::Whole => {
                        out.push_str("[]");
                        Text::Whole
                    }
                    other => other,
                },
            },
            TyKind::Tuple(ts) => {
                out.push('[');
                match ts.first().map(|&t| self.beginning(b, t, depth + 1, out)) {
                    Some(Text::Unnamed) => Text::Unnamed,
                    _ => Text::Open,
                }
            }
            TyKind::FnPtr { rest, params, .. } => {
                out.push_str(if *rest { "fn...(" } else { "fn(" });
                match params.first() {
                    None => {
                        out.push_str(") => ");
                        Text::Open
                    }
                    Some(&t) => match self.beginning(b, t, depth + 1, out) {
                        Text::Unnamed => Text::Unnamed,
                        _ => Text::Open,
                    },
                }
            }
            _ => Text::Open,
        }
    }
}
