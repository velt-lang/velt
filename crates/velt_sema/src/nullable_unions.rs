//! Does the program write a union with `null` and a member that may be a `void` in generic code
//! (`R | Promise<R> | null`)? At `R = void` the union without the `null` would be a `T |
//! undefined`, and a value can't hold `null` and `undefined` apart in generic code yet (#930): such
//! a program keeps its unions' `void` members as they are (`hir::Program::void_members_kept`).
//!
//! A type applied to a parameter counts as well where it may name such a union (`type MaybeP<R> = R
//! | Promise<R>`, `MaybeP<R> | null`). A class or an interface is none, so `Promise<R> | null` and
//! `next: Node<T> | null` keep nothing: with the `void` members kept, an array of `void |
//! Promise<void>` is no `(T | Promise<T>)[]`. Types are told by name, over all of the program's
//! modules: a name that is an alias in one of them, or unknown, may be a union.

use rustc_hash::FxHashSet;

use velt_syntax::ast::{self, ExprKind as E, ItemKind as I, TypeExprKind as K};
use velt_syntax::visit::Visit;

/// Generic classes and interfaces of the standard library that need no import.
const STD: [&str; 14] = [
    "Array",
    "AsyncGenerator",
    "AsyncIterable",
    "Generator",
    "Iterable",
    "Map",
    "Promise",
    "ReadonlyArray",
    "ReadonlyMap",
    "ReadonlySet",
    "Set",
    "WeakMap",
    "WeakRef",
    "WeakSet",
];

/// What one module writes.
#[derive(Default)]
pub(crate) struct NullableUnions {
    /// A union with `null`, a type parameter and another member.
    open: bool,
    /// The types applied to a type parameter beside `null`.
    applied: FxHashSet<String>,
    /// The classes, structs and interfaces, and the aliases of a type that is no union.
    single: FxHashSet<String>,
    /// The other aliases, and the names an import or an export gives.
    maybe: FxHashSet<String>,
}

/// Do the `modules` together write such a union (module docs)?
pub(crate) fn keep_void<'a>(modules: impl Iterator<Item = &'a NullableUnions> + Clone) -> bool {
    let known = |t: &String| {
        let any = |f: fn(&NullableUnions) -> &FxHashSet<String>| {
            modules.clone().any(|m| f(m).contains(t))
        };
        !any(|m| &m.maybe) && (STD.contains(&t.as_str()) || any(|m| &m.single))
    };
    (modules.clone()).any(|m| m.open || !m.applied.iter().all(known))
}

impl Unions<'_> {
    /// What the walked module writes.
    pub(crate) fn found(self) -> NullableUnions {
        let mut found = self.found;
        let param = |t: &ast::TypeExpr| {
            matches!(&t.kind, K::Named { path, args }
            if path.len() == 1 && args.is_empty() && self.params.contains(path[0].name.as_str()))
        };
        for ms in self.nullable {
            let values = (ms.iter())
                .filter(|m| !matches!(m.kind, K::Null | K::Undefined | K::Void))
                .count();
            found.open |= values > 1 && ms.iter().any(param);
            for m in ms {
                match &m.kind {
                    K::Named { path, args } if args.iter().any(param) => match &path[..] {
                        [name] => {
                            found.applied.insert(name.name.clone());
                        }
                        _ => found.open = true,
                    },
                    _ => {}
                }
            }
        }
        found
    }
}

/// The visitor of one module, driven by the one walk of `source_scans`.
#[derive(Default)]
pub(crate) struct Unions<'a> {
    params: FxHashSet<&'a str>,
    nullable: Vec<&'a [ast::TypeExpr]>,
    found: NullableUnions,
}

impl<'a> Unions<'a> {
    fn declare(&mut self, generics: &'a [ast::GenericParam]) {
        self.params
            .extend(generics.iter().map(|g| g.name.name.as_str()));
    }
}

impl<'a> Visit<'a> for Unions<'a> {
    fn item(&mut self, i: &'a ast::Item) {
        match &i.kind {
            I::Class(t) | I::Struct(t) => {
                self.found.single.insert(t.name.name.clone());
                self.declare(&t.generics);
                t.methods
                    .iter()
                    .for_each(|m| self.declare(&m.decl.sig.generics));
            }
            I::Interface(t) => {
                self.found.single.insert(t.name.name.clone());
                self.declare(&t.generics);
                t.methods.iter().for_each(|m| self.declare(&m.sig.generics));
            }
            I::TypeAlias(t) => {
                let names = match &t.ty.kind {
                    K::Function { .. }
                    | K::Object(_)
                    | K::IndexSig { .. }
                    | K::Array(_)
                    | K::Tuple { .. } => &mut self.found.single,
                    _ => &mut self.found.maybe,
                };
                names.insert(t.name.name.clone());
                self.declare(&t.generics);
            }
            I::Import(t) => {
                let given = t.names.iter().filter_map(|n| n.alias.as_ref());
                self.found.maybe.extend(given.map(|a| a.name.clone()));
            }
            _ => {}
        }
    }
    fn function(&mut self, sig: &'a ast::FnSig, _: &'a ast::Block) {
        self.declare(&sig.generics);
    }
    fn expr(&mut self, e: &'a ast::Expr) {
        if let E::Arrow { type_params, .. } = &e.kind {
            self.declare(type_params);
        }
    }
    fn ty(&mut self, t: &'a ast::TypeExpr) {
        match &t.kind {
            K::GenericFunction { type_params, .. } => self.declare(type_params),
            K::Union(ms) if ms.iter().any(|m| matches!(m.kind, K::Null)) => self.nullable.push(ms),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keeps(sources: &[&str]) -> bool {
        let modules: Vec<NullableUnions> = (sources.iter())
            .map(|s| {
                let (module, diags) = velt_syntax::parse_file(velt_common::FileId(0), s);
                assert!(diags.is_empty(), "{s}: {diags:?}");
                let mut unions = Unions::default();
                velt_syntax::visit::walk_module(&module, &mut unions);
                unions.found()
            })
            .collect();
        keep_void(modules.iter())
    }

    #[test]
    fn a_union_that_may_hold_a_void_beside_null_keeps_it() {
        let alias = "export type MaybeP<R> = R | Promise<R>;";
        let used = "import { MaybeP } from \"./a\"; class C<R> { v: MaybeP<R> | null = null; }";
        for sources in [
            &["class C<R> { v: R | Promise<R> | null = null; }"][..],
            &["type Slot<T> = { value: T | Error | null };"],
            &[alias, used],
            // A class of the name elsewhere doesn't tell which one is meant.
            &[alias, used, "class MaybeP<R> { r: R | undefined; }"],
            &["import { Box as Held } from \"./a\"; function f<R>(x: Held<R> | null): void {}"],
            &["import { Unknown } from \"pkg\"; function f<R>(x: Unknown<R> | null): void {}"],
            &["import * as m from \"./a\"; function f<R>(x: m.Box<R> | null): void {}"],
        ] {
            assert!(keeps(sources), "{sources:?}");
        }
    }

    #[test]
    fn a_class_an_interface_or_a_function_beside_null_keeps_none() {
        for sources in [
            &["class Node<T> { next: Node<T> | null = null; }"][..],
            &["function f<R>(p: Promise<R> | null, m: Map<string, R> | null): void {}"],
            &["type Read<R> = () => R; class C<R> { read: Read<R> | null = null; }"],
            &["function f<R>(x: R | null, y: R | Promise<R>): void {}"],
            &[
                "export interface Src<T> { get(): T }",
                "import { Src } from \"./a\"; class C<T> { s: Src<T> | null = null; }",
            ],
        ] {
            assert!(!keeps(sources), "{sources:?}");
        }
    }
}
