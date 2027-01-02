//! A written type by position: with a number for each type parameter it names and for each name it binds
//! itself (a mapped type's key, `infer X`), so that `A[B]` in one definition and `T[K]` in another are one
//! text, as they are one type with the parameters put in.

use std::fmt::Write;

use velt_syntax::ast::{self, TypeExprKind as K};

/// A type by position ([`Positional::of`]).
pub(super) struct Positional {
    pub text: String,
    /// The type parameters it names, in the order of their numbers.
    pub named: Vec<usize>,
    /// It names only those and built-in types, in forms that mean the same in every module.
    pub closed: bool,
}

/// How the type parameters are numbered.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Numbers {
    /// As they are declared.
    Declared,
    /// As the type names them first: `T[K]` is the same with `K` declared before `T`.
    Named,
}

impl Positional {
    /// `t` in a definition with the type parameters `params`; `None` for a type whose text alone doesn't
    /// tell what it is: with a function type, whose thrown types depend on its place, a type query, or `this`.
    pub fn of(t: &ast::TypeExpr, params: &[&str], numbers: Numbers) -> Option<Positional> {
        let mut w = Writer {
            params,
            numbers,
            bound: vec![],
            out: Positional {
                text: String::new(),
                named: vec![],
                closed: true,
            },
        };
        w.ty(t)?;
        Some(w.out)
    }
}

struct Writer<'t> {
    params: &'t [&'t str],
    numbers: Numbers,
    /// The names bound around the type being written, innermost last.
    bound: Vec<&'t str>,
    out: Positional,
}

impl<'t> Writer<'t> {
    fn put(&mut self, text: &str) {
        self.out.text.push_str(text);
    }

    /// `open`, the types `ts` and `)`.
    fn list(&mut self, open: &str, ts: impl IntoIterator<Item = &'t ast::TypeExpr>) -> Option<()> {
        self.put(open);
        for t in ts {
            self.ty(t)?;
            self.put(",");
        }
        self.put(")");
        Some(())
    }

    fn name(&mut self, name: &'t str) -> Option<()> {
        if let Some(at) = self.bound.iter().rposition(|b| *b == name) {
            _ = write!(self.out.text, "${at}");
        } else if let Some(i) = self.params.iter().rposition(|p| *p == name) {
            let known = self.out.named.iter().position(|n| *n == i);
            let next = self.out.named.len();
            let number = match self.numbers {
                Numbers::Declared => i,
                Numbers::Named => known.unwrap_or(next),
            };
            if known.is_none() {
                self.out.named.push(i);
            }
            _ = write!(self.out.text, "#{number}");
        } else if name == "this" {
            return None;
        } else {
            self.out.closed &= matches!(
                name,
                "string"
                    | "number"
                    | "boolean"
                    | "bigint"
                    | "symbol"
                    | "any"
                    | "unknown"
                    | "never"
                    | "object"
            );
            self.put(name);
        }
        Some(())
    }

    fn ty(&mut self, t: &'t ast::TypeExpr) -> Option<()> {
        match &t.kind {
            K::Named { path, args } => {
                match &path[..] {
                    [one] => self.name(&one.name)?,
                    _ => {
                        self.out.closed = false;
                        let path: Vec<&str> = path.iter().map(|p| p.name.as_str()).collect();
                        self.put(&path.join("."));
                    }
                }
                if !args.is_empty() {
                    self.list("<", args)?;
                }
            }
            K::Array(e) => self.list("array(", [&**e])?,
            K::KeyOf(e) => self.list("keyof(", [&**e])?,
            K::TupleRest(e) => {
                self.out.closed = false;
                self.list("rest(", [&**e])?;
            }
            K::TupleOptional(e) => {
                self.out.closed = false;
                self.list("optional(", [&**e])?;
            }
            K::Tuple { elems, readonly } => self.list(
                if *readonly {
                    "readonly tuple("
                } else {
                    "tuple("
                },
                elems,
            )?,
            K::Union(ts) => self.list("union(", ts)?,
            K::Intersection(ts) => self.list("intersection(", ts)?,
            K::Indexed { object, key } => self.list("indexed(", [&**object, &**key])?,
            K::TemplateLiteral { quasis, types } => {
                _ = write!(self.out.text, "template{quasis:?}");
                self.list("(", types)?;
            }
            K::Object(fields) => {
                self.put("object(");
                for f in fields {
                    // (Its accessors are how it was written; a computed name is one of its module.)
                    self.out.closed &= !f.name.name.starts_with('[');
                    let name = &f.name.name;
                    _ = write!(self.out.text, "{name:?} {} {}:", f.optional, f.readonly);
                    self.ty(&f.ty)?;
                    self.put(",");
                }
                self.put(")");
            }
            K::Literal(l) => {
                _ = write!(self.out.text, "literal {} {:?}", l.negative, l.lit);
            }
            K::Null => self.put("null"),
            K::Undefined => self.put("undefined"),
            K::Void => self.put("void"),
            K::Infer(id) => {
                self.put("infer ");
                self.name(&id.name)?;
            }
            K::Mapped(m) => {
                _ = write!(self.out.text, "mapped {:?} {:?}(", m.readonly, m.optional);
                self.ty(&m.source)?;
                self.bound.push(&m.param.name);
                self.put(" as ");
                if let Some(n) = &m.name {
                    self.ty(n)?;
                }
                self.put(":");
                self.ty(&m.value)?;
                self.put(")");
                self.bound.pop();
            }
            K::Conditional(c) => {
                self.put("if(");
                self.ty(&c.check)?;
                let around = self.bound.len();
                self.bound.extend(super::infer_names_ref(&c.extends));
                self.put(" extends ");
                self.ty(&c.extends)?;
                self.put("?");
                self.ty(&c.then)?;
                self.bound.truncate(around);
                self.put(":");
                self.ty(&c.else_)?;
                self.put(")");
            }
            K::Function { .. }
            | K::GenericFunction { .. }
            | K::Construct { .. }
            | K::IndexSig { .. }
            | K::Callable { .. }
            | K::Query(_)
            | K::Predicate { .. }
            | K::Weak(_) => return None,
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Numbers, Positional};
    use velt_syntax::ast;

    /// The body of `type X<params> = body`.
    fn of(params: &[&str], body: &str) -> Positional {
        let src = format!("type X<{}> = {body};", params.join(", "));
        let (module, diags) = velt_syntax::parse_file(velt_common::FileId(0), &src);
        assert!(diags.is_empty(), "{src}: {diags:?}");
        let ast::ItemKind::TypeAlias(a) = &module.items[0].kind else {
            panic!("{src}")
        };
        Positional::of(&a.ty, params, Numbers::Named).expect("a form it knows")
    }

    #[test]
    fn letters_say_nothing() {
        let same = [
            ("A[B]", "T[K]"),
            ("keyof A", "keyof T"),
            ("{ [P in keyof A]: A[P] }", "{ [Q in keyof T]: T[Q] }"),
            ("{ [P in B]?: A[P][] }", "{ [K2 in K]?: T[K2][] }"),
            (
                "A extends (infer E)[] ? E : B",
                "T extends (infer U)[] ? U : K",
            ),
            ("`on${A}`", "`on${T}`"),
            ("{ a: A; b?: B }", "{ a: T; b?: K }"),
        ];
        for (one, other) in same {
            let (one, other) = (of(&["A", "B"], one), of(&["T", "K"], other));
            assert_eq!(one.text, other.text);
            assert_eq!(one.named, other.named);
        }
        // By their first use, wherever they are declared.
        let (one, other) = (of(&["A", "B"], "A[B]"), of(&["K", "X", "T"], "T[K]"));
        assert_eq!(one.text, other.text);
        assert_eq!((one.named, other.named), (vec![0, 1], vec![2, 0]));
    }

    #[test]
    fn another_type_is_another_text() {
        let differ = [
            ("A[B]", "B[A][B]"),
            ("A[keyof A]", "A[B]"),
            ("{ [P in keyof A]: A[P] }", "{ [P in keyof A]: A[B] }"),
            ("{ [P in keyof A]: A[P] }", "{ [P in keyof A]?: A[P] }"),
            (
                "{ [P in keyof A]: A[P] }",
                "{ readonly [P in keyof A]: A[P] }",
            ),
            // The nearer `P`, and the one around it.
            (
                "{ [P in keyof A]: { [Q in keyof B]: P } }",
                "{ [P in keyof A]: { [P in keyof B]: P } }",
            ),
            (
                "A extends (infer E)[] ? E : B",
                "A extends (infer E)[] ? A : B",
            ),
            ("`on${A}`", "`off${A}`"),
            ("{ a: A }", "{ b: A }"),
            ("{ a: A }", "{ a?: A }"),
            ("A extends string ? 1 : 2", "A extends string ? 1 : 3"),
        ];
        for (one, other) in differ {
            assert_ne!(of(&["A", "B"], one).text, of(&["A", "B"], other).text);
        }
        assert!(of(&["A"], "keyof A").closed);
        assert!(!of(&["A"], "A extends Row ? 1 : 2").closed);
    }
}
