//! `typeof a` in the types of a function's own signature, where `a` is one of its parameters
//! (`(a: Row, b: typeof a): typeof a.id`): the type written for that parameter, and for
//! `typeof a.id` its member's (`Row["id"]`). The parameter hides an outer `a`. A parameter without
//! a written type, or one a pattern binds, is left to the checker.
//!
//! Only for a module that is compiled: the formatter prints types as they are written.

use super::Parser;
use crate::ast::*;

/// The signature's parameters with their types.
pub(super) type Params = Vec<(String, TypeExpr)>;

impl Parser<'_> {
    /// Has a type query been read since `before` (`Parser::queries` then), in a module that is
    /// compiled?
    pub(super) fn queried_since(&self, before: u32) -> bool {
        self.queries != before && self.pack_numbers
    }

    /// Answers the queries read since `before` in the types of an arrow, a function expression or an
    /// object literal's method.
    pub(super) fn answer_arrow(
        &self,
        before: u32,
        params: &mut [ArrowParam],
        ret: &mut Option<TypeExpr>,
    ) {
        if self.queried_since(before) {
            let known = of_arrow(params);
            if let Some(ret) = ret {
                in_type(ret, &known);
            }
        }
    }
}

/// The parameters of a signature, once the queries among their types are answered.
pub(super) fn of_params(params: &mut [Param]) -> Params {
    let mut known = (params.iter().filter(|p| p.pattern.is_none()))
        .map(|p| (p.name.name.clone(), p.ty.clone()))
        .collect();
    answer(params.iter_mut().map(|p| &mut p.ty), &mut known);
    known
}

/// [`of_params`] for an arrow's parameters, whose types may be left out.
fn of_arrow(params: &mut [ArrowParam]) -> Params {
    let mut known = (params.iter().filter(|p| p.pattern.is_none()))
        .filter_map(|p| Some((p.name.name.clone(), (**p.ty.as_ref()?).clone())))
        .collect();
    let types = params.iter_mut().filter_map(|p| p.ty.as_deref_mut());
    answer(types, &mut known);
    known
}

/// So many queries answered in one round are the last.
const MOST: usize = 256;

/// Answers the queries in `types`, and those in `known` themselves: `(a: T, b: typeof a, c: typeof
/// b)`. Two parameters that name each other (TypeScript's TS2502) keep their queries, and so do those of a
/// signature whose answers would double again and again (`b: [typeof a, typeof a], c: [typeof b, typeof b]`, …).
pub(super) fn answer<'t>(types: impl Iterator<Item = &'t mut TypeExpr>, known: &mut Params) {
    for _ in 0..known.len().min(8) {
        let before = known.clone();
        let answered: usize = (known.iter_mut()).map(|(_, t)| in_type(t, &before)).sum();
        if answered == 0 || answered > MOST {
            break;
        }
    }
    for t in types {
        in_type(t, known);
    }
}

/// Answers the queries in `t` by `known`, and gives how many.
pub(super) fn in_type(t: &mut TypeExpr, known: &[(String, TypeExpr)]) -> usize {
    use TypeExprKind as K;
    let each = |ts: &mut [TypeExpr]| ts.iter_mut().map(|t| in_type(t, known)).sum::<usize>();
    let fields = |fs: &mut [ObjectTypeField]| {
        (fs.iter_mut())
            .map(|f| {
                let accessors = f.accessors.iter_mut();
                in_type(&mut f.ty, known)
                    + accessors.map(|a| in_type(&mut a.ty, known)).sum::<usize>()
            })
            .sum::<usize>()
    };
    match &mut t.kind {
        K::Query(path) => {
            let Some((first, rest)) = path.split_first() else {
                return 0;
            };
            // (A default's type, written without the word, is no query: `default_types::placed`.)
            if first.span.lo == t.span.lo {
                return 0;
            }
            let Some((_, ty)) = known.iter().find(|(n, _)| *n == first.name) else {
                return 0;
            };
            let span = t.span;
            let whole = TypeExpr {
                kind: ty.kind.clone(),
                span,
            };
            let member = |object: TypeExpr, m: &Ident| TypeExpr {
                kind: K::Indexed {
                    object: Box::new(object),
                    key: Box::new(TypeExpr {
                        kind: K::Literal(SignedLit {
                            lit: Lit::Str(m.name.clone()),
                            negative: false,
                        }),
                        span: m.span,
                    }),
                },
                span,
            };
            *t = rest.iter().fold(whole, member);
            1
        }
        K::Named { args, .. } => each(args),
        K::Array(t) | K::KeyOf(t) | K::Weak(t) | K::TupleRest(t) | K::TupleOptional(t) => {
            in_type(t, known)
        }
        K::Tuple { elems, .. } => each(elems),
        K::Union(ts) | K::Intersection(ts) => each(ts),
        K::TemplateLiteral { types, .. } => each(types),
        K::Indexed { object, key } => in_type(object, known) + in_type(key, known),
        K::Object(fs) => fields(fs),
        K::IndexSig {
            fields: fs,
            key,
            value,
            ..
        } => fields(fs) + in_type(&mut key.ty, known) + in_type(value, known),
        K::Function {
            params,
            ret,
            throws,
            ..
        } => {
            let thrown = throws.as_mut().map_or(0, |t| in_type(t, known));
            each(params) + in_type(ret, known) + thrown
        }
        K::GenericFunction { ty, .. } | K::Construct { ty, .. } => in_type(ty, known),
        K::Conditional(c) => {
            in_type(&mut c.check, known)
                + in_type(&mut c.extends, known)
                + in_type(&mut c.then, known)
                + in_type(&mut c.else_, known)
        }
        K::Mapped(m) => {
            let name = m.name.as_mut().map_or(0, |t| in_type(t, known));
            in_type(&mut m.source, known) + in_type(&mut m.value, known) + name
        }
        K::Predicate { ty: Some(ty), .. } => in_type(ty, known),
        K::Callable { sigs, members } => {
            let mut changed = in_type(members, known);
            for s in sigs {
                // Its own parameters hide these.
                let own = |n: &str| s.sig.params.iter().any(|p| p.name.name == n);
                let outer: Params = known.iter().filter(|(n, _)| !own(n)).cloned().collect();
                for p in &mut s.sig.params {
                    changed += in_type(&mut p.ty, &outer);
                }
                changed += s.sig.ret.as_mut().map_or(0, |t| in_type(t, &outer));
            }
            changed
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use crate::ast::{ItemKind, TypeExprKind};
    use velt_common::FileId;

    /// The types of the parameters of `f` in `src`, and its result's, each as its kind.
    fn kinds(src: &str) -> Vec<String> {
        let (module, diags) = crate::parse_file(FileId(0), src);
        assert!(diags.is_empty(), "{diags:?}");
        let Some(ItemKind::Function(f)) = module.items.first().map(|i| &i.kind) else {
            panic!("expected a function");
        };
        let types = f.sig.params.iter().map(|p| &p.ty).chain(&f.sig.ret);
        types
            .map(|t| match &t.kind {
                TypeExprKind::Named { path, .. } => path[0].name.clone(),
                TypeExprKind::Query(path) => format!("typeof {}", path[0].name),
                TypeExprKind::Indexed { .. } => "member".into(),
                _ => "other".into(),
            })
            .collect()
    }

    #[test]
    fn a_query_of_a_parameter_is_its_type() {
        assert_eq!(
            kinds("function f(a: A, b: typeof a, c: typeof b): typeof c.d {}"),
            ["A", "A", "A", "member"]
        );
        assert_eq!(
            kinds("function f(b: typeof a, a: A): typeof x {}"),
            ["A", "A", "typeof x"]
        );
    }

    #[test]
    fn two_that_name_each_other_end() {
        let found = kinds("function f(a: typeof b, b: typeof a) {}");
        assert!(found.iter().all(|t| t.starts_with("typeof")), "{found:?}");
    }

    #[test]
    fn answers_that_double_end() {
        let of = |i: usize| format!("a{i}: [typeof a{p}, typeof a{p}]", p = i - 1);
        let more: Vec<String> = (1..60).map(of).collect();
        let found = kinds(&format!("function f(a0: A, {}) {{}}", more.join(", ")));
        assert_eq!(found.len(), 60);
    }

    #[test]
    fn the_formatter_reads_them_as_written() {
        let src = "function f(a: A, b: typeof a) {}";
        let (module, _) = crate::parse_file_unpacked(FileId(0), src);
        let Some(ItemKind::Function(f)) = module.items.first().map(|i| &i.kind) else {
            panic!("expected a function");
        };
        assert!(matches!(f.sig.params[1].ty.kind, TypeExprKind::Query(_)));
    }
}
