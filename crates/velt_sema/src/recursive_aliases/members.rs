//! Object types written inside a recursive alias that is not one itself (#5554): the members of
//! `type Tree = { leaf: number } | { l: Tree | null; r: Tree | null }`. A union holds its members
//! inline, so a member that holds the union would contain itself; a field-only interface is
//! stored behind a pointer when it does (`collect::field_only`). So such an object type is
//! written as an interface without a name, declared beside the alias: `Tree | null` in its
//! fields is then resolved on its own, when the alias has its members.
//!
//! Only an object type that needs it is moved. One that names the alias just as an element
//! (`{ kids: Tree[] }`) stays an object type, as `recursive_unions` handles it. In a generic
//! alias every one that names it is moved: there `Tree<T>` is known only at its arguments, and
//! generic code would read a field of a type it doesn't know (`t.kids[0].l`).

use rustc_hash::FxHashSet;
use velt_syntax::ast::{self, TypeExprKind as K};

use super::{any_name, cycles, interface_field, Cycles, Expander};

/// In a member's name, between the alias's and its number: no name a program can write.
const MARK: char = '~';

/// The recursive alias that the object type named `name` was moved out of, if it was.
pub(crate) fn member_of(name: &str) -> Option<&str> {
    name.split_once(MARK).map(|(alias, _)| alias)
}

/// `items` with the object types that hold the recursive alias they are written in as interfaces
/// of their own; `None` when there are none.
pub(super) fn lift(items: &[ast::Item]) -> Option<Vec<ast::Item>> {
    let Cycles { aliases, cycles } = cycles(items);
    let mut out: Option<Vec<ast::Item>> = None;
    for on in &cycles {
        let cycle: FxHashSet<&str> = on.iter().map(|&w| aliases[w].name.name.as_str()).collect();
        for &w in on {
            let mut l = Lift {
                alias: aliases[w],
                cycle: &cycle,
                items,
                made: vec![],
            };
            let Some(ty) = l.lifted(&aliases[w].ty) else {
                continue;
            };
            let made = l.made;
            let out = out.get_or_insert_with(|| items.to_vec());
            let own = out.iter_mut().find_map(|i| match &mut i.kind {
                ast::ItemKind::TypeAlias(a) if a.name.span == aliases[w].name.span => Some(a),
                _ => None,
            });
            if let Some(a) = own {
                a.ty = ty;
                out.extend(made);
            }
        }
    }
    out
}

/// The object types being moved out of one alias.
struct Lift<'a> {
    alias: &'a ast::TypeAlias,
    /// The aliases on its cycle, itself included.
    cycle: &'a FxHashSet<&'a str>,
    items: &'a [ast::Item],
    made: Vec<ast::Item>,
}

impl<'a> Lift<'a> {
    /// `t` with the object types in it that hold the alias replaced by their interfaces' names;
    /// `None` when it has none.
    fn lifted(&mut self, t: &'a ast::TypeExpr) -> Option<ast::TypeExpr> {
        let kind = match &t.kind {
            K::Object(fs) => {
                if !fs.iter().any(|f| self.holds(&f.ty)) {
                    return None;
                }
                self.interface(fs.iter().map(interface_field).collect(), t)
            }
            K::Intersection(_) if self.holds(t) => {
                let mut x = Expander::new(self.items);
                x.generics = generics(self.alias);
                x.object_parts(t).ok()?;
                self.interface(x.fields, t)
            }
            K::Union(ts) => K::Union(self.each(ts)?),
            K::Tuple { elems, readonly } => K::Tuple {
                elems: self.each(elems)?,
                readonly: *readonly,
            },
            K::Named { path, args } => K::Named {
                path: path.clone(),
                args: self.each(args)?,
            },
            K::Array(e) => K::Array(Box::new(self.lifted(e)?)),
            K::TupleRest(e) => K::TupleRest(Box::new(self.lifted(e)?)),
            K::TupleOptional(e) => K::TupleOptional(Box::new(self.lifted(e)?)),
            K::Function {
                params,
                ret,
                throws,
                rest,
            } => {
                let (ps, r) = (self.each(params), self.lifted(ret));
                if ps.is_none() && r.is_none() {
                    return None;
                }
                K::Function {
                    params: ps.unwrap_or_else(|| params.clone()),
                    ret: r.map_or_else(|| ret.clone(), Box::new),
                    throws: throws.clone(),
                    rest: *rest,
                }
            }
            K::IndexSig {
                fields,
                key,
                value,
                readonly,
            } => K::IndexSig {
                fields: fields.clone(),
                key: key.clone(),
                value: Box::new(self.lifted(value)?),
                readonly: *readonly,
            },
            _ => return None,
        };
        Some(ast::TypeExpr { kind, span: t.span })
    }

    /// [`Self::lifted`] for each of `ts`; `None` when none has one.
    fn each(&mut self, ts: &'a [ast::TypeExpr]) -> Option<Vec<ast::TypeExpr>> {
        let new: Vec<_> = ts.iter().map(|t| self.lifted(t)).collect();
        new.iter().any(Option::is_some).then(|| {
            (new.into_iter().zip(ts))
                .map(|(n, t)| n.unwrap_or_else(|| t.clone()))
                .collect()
        })
    }

    /// Declares the interface of `fields`, written at `t`, and names it.
    fn interface(&mut self, fields: Vec<ast::Field>, t: &ast::TypeExpr) -> K {
        let name = ast::Ident {
            name: format!("{}{MARK}{}", self.alias.name.name, self.made.len()),
            span: t.span,
        };
        let decl = ast::InterfaceDecl {
            name: name.clone(),
            generics: self.alias.generics.clone(),
            extends: vec![],
            fields,
            methods: vec![],
            call_sigs: vec![],
        };
        self.made.push(ast::Item {
            kind: ast::ItemKind::Interface(decl),
            exported: false,
            span: t.span,
        });
        let own = |g: &ast::GenericParam| ast::TypeExpr {
            kind: K::Named {
                path: vec![ast::Ident {
                    name: g.name.name.clone(),
                    span: t.span,
                }],
                args: vec![],
            },
            span: t.span,
        };
        K::Named {
            path: vec![name],
            args: self.alias.generics.iter().map(own).collect(),
        }
    }

    /// Does `t` name an alias of the cycle?
    fn names(&self, t: &ast::TypeExpr) -> bool {
        any_name(t, &mut |n| self.cycle.contains(n))
    }

    /// Does an object type with a field of type `t` hold the alias, or name it where
    /// `recursive_unions` can't resolve it?
    fn holds(&self, t: &ast::TypeExpr) -> bool {
        match &t.kind {
            _ if !self.alias.generics.is_empty() => self.names(t),
            K::Array(e) => self.behind(e),
            K::Named { path, args } if path.len() == 1 && on_heap(&path[0].name) => {
                args.iter().any(|a| self.behind(a))
            }
            K::Function { params, ret, .. } => {
                params.iter().any(|p| self.behind(p)) || self.behind(ret)
            }
            K::IndexSig { fields, value, .. } => {
                self.behind(value) || fields.iter().any(|f| self.holds(&f.ty))
            }
            _ => self.names(t),
        }
    }

    /// Does `t`, which its holder refers to (an element, a value, a parameter), name the cycle
    /// where `recursive_unions` can't resolve it? It can when `t` is the alias itself, or the
    /// alias or nothing.
    fn behind(&self, t: &ast::TypeExpr) -> bool {
        match &t.kind {
            K::Named { path, .. } if path.len() == 1 && path[0].name == self.alias.name.name => {
                false
            }
            K::Union(ts) => {
                let nothing = |t: &&ast::TypeExpr| !matches!(t.kind, K::Null | K::Undefined);
                match ts.iter().filter(nothing).collect::<Vec<_>>()[..] {
                    [one] => self.behind(one),
                    _ => self.names(t),
                }
            }
            _ => self.holds(t),
        }
    }
}

/// The names of `a`'s type parameters.
fn generics(a: &ast::TypeAlias) -> Vec<&str> {
    a.generics.iter().map(|g| g.name.name.as_str()).collect()
}

/// The std types that refer to values of their type arguments.
fn on_heap(name: &str) -> bool {
    matches!(
        name,
        "Array"
            | "ReadonlyArray"
            | "Map"
            | "ReadonlyMap"
            | "Set"
            | "ReadonlySet"
            | "Promise"
            | "Record"
    )
}

#[cfg(test)]
mod tests {
    use velt_common::FileId;
    use velt_syntax::ast;

    /// The interfaces made of the object types in `src`'s aliases, and their fields.
    fn moved(src: &str) -> Vec<(String, usize)> {
        let (m, d) = velt_syntax::parse_file(FileId(0), src);
        assert!(d.is_empty(), "{d:?}");
        let items = super::lift(&m.items).unwrap_or_default();
        (items.iter())
            .filter_map(|i| match &i.kind {
                ast::ItemKind::Interface(d) => Some((d.name.name.clone(), d.fields.len())),
                _ => None,
            })
            .collect()
    }

    fn names(src: &str) -> Vec<String> {
        moved(src).into_iter().map(|(n, _)| n).collect()
    }

    /// Beside a nothing or another type, by value, in a tuple or an object type, or beside
    /// another type in an array: the object type holds its union, or can't be resolved in it.
    #[test]
    fn an_object_type_that_holds_its_union_becomes_an_interface() {
        for t in [
            "U",
            "U | null",
            "undefined | U",
            "U | number",
            "[U, number]",
            "{ in: U }",
            "(U | number)[]",
            "() => U | string",
        ] {
            let src = format!("type U = {{ a: number }} | {{ b: number; u: {t} }};");
            assert_eq!(moved(&src), [("U~0".to_string(), 2)], "{t}");
        }
        assert_eq!(names("type U = string | { u?: U }[];"), ["U~0"]);
        assert_eq!(
            names("type U = string | ({ a: number } & { u: U });"),
            ["U~0"]
        );
        assert_eq!(
            names("type T<X> = X | { l: T<X> } | { r: T<X> };"),
            ["T~0", "T~1"]
        );
    }

    /// Where the union is only referred to, the object type stays what it was.
    #[test]
    fn an_object_type_that_refers_to_its_union_stays() {
        for t in [
            "U[]",
            "(U | null)[]",
            "Map<string, U>",
            "Record<string, U | undefined>",
            "{ [key: string]: U }",
            "(u: U) => U | null",
            "number",
        ] {
            let src = format!("type U = {{ a: number }} | {{ u: {t} }};");
            assert_eq!(names(&src), [""; 0], "{t}");
        }
        assert_eq!(names("type A = { b: B }; type B = { n: number };"), [""; 0]);
        // But in a generic one.
        assert_eq!(names("type U<T> = T | { u: U<T>[] };"), ["U~0"]);
    }

    /// Unions that name each other: every object type that names the cycle.
    #[test]
    fn unions_that_name_each_other_are_taken_together() {
        assert_eq!(
            names("type A = string | { b: B[] }; type B = number | { a: A | null };"),
            ["B~0", "A~0"]
        );
    }
}
