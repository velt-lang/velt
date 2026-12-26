//! The skeleton of a std file's parse: the items a check still reads of a std module when it
//! takes std's definitions from std's unit on disk (`velt_sema` `units::disk`,
//! docs/internals/design/build-architecture.md "std's unit without std's files parsed"). std's
//! snapshot keeps one with each file ([`crate::std_snapshot`]), so such a check decodes a
//! fraction of std's syntax ([`crate::LoadOptions::std_skeletons`]).
//!
//! What it keeps, and who reads it:
//! - imports and re-exports whole: the loader resolves them, and names are looked up along them;
//! - augmentations and namespaces whole (`namespaces`, `interface_merge`);
//! - `extend` blocks without their methods, and top-level statements as their function without
//!   a body: the module has effects ([`crate::wanted::has_effects`]);
//! - functions with overloads (an import of one takes its signatures too, `overloads`),
//!   generated functions (`veltc`'s `generate`), and `unsafe` ones, without bodies;
//! - C functions, `unsafe` and decorator declarations, and the names of classes and structs: what
//!   only trusted packages may import (`veltc`'s `native/trust.rs`), with a class's base and
//!   overloaded methods, which a program's class that extends it may override (`overloads`);
//! - aliases of function types and of named types, and interfaces with call signatures, which
//!   become such aliases (`generic_arrows`, `call_sigs`);
//! - exported string constants, and those that may be a symbol's key (`global_this`).
//!
//! Everything else the check finds in std's unit, as it does for a module the program does not
//! reach at all, which it has no syntax of.

use velt_syntax::ast::{self, ItemKind, TypeExprKind};

use crate::wanted::is_statements;

/// The skeleton of std module `module`.
pub(crate) fn skeleton(module: &ast::Module) -> ast::Module {
    let items = (module.items.iter())
        .filter_map(|item| {
            Some(ast::Item {
                kind: kept(&item.kind, item.exported)?,
                exported: item.exported,
                span: item.span,
            })
        })
        .collect();
    ast::Module {
        items,
        span: module.span,
        jsx_import_source: module.jsx_import_source.clone(),
        typescript: module.typescript,
        value_catches: module.value_catches.clone(),
        fn_names: module.fn_names.clone(),
    }
}

/// What is kept of an item (`None`: nothing).
fn kept(kind: &ItemKind, exported: bool) -> Option<ItemKind> {
    Some(match kind {
        ItemKind::Import(_) | ItemKind::Augment(_) | ItemKind::Namespace(_) => kind.clone(),
        ItemKind::Extend(x) => ItemKind::Extend(ast::ExtendDecl {
            generics: x.generics.clone(),
            target: x.target.clone(),
            implements: x.implements.clone(),
            methods: vec![],
        }),
        ItemKind::Function(f) => {
            let kept = !f.overloads.is_empty()
                || f.sig.generator.is_some()
                || f.sig.is_unsafe
                || is_statements(f);
            if !kept {
                return None;
            }
            ItemKind::Function(ast::FnDecl {
                sig: f.sig.clone(),
                body: ast::Block {
                    stmts: vec![],
                    span: f.body.span,
                }
                .into(),
                overloads: f.overloads.clone(),
            })
        }
        ItemKind::ExternFn(sig) if sig.is_unsafe || sig.c.is_some() || sig.is_decorator => {
            kind.clone()
        }
        ItemKind::Class(t) => ItemKind::Class(ast::TypeDecl {
            extends: t.extends.clone(),
            methods: overloaded(&t.methods),
            ..named(t)
        }),
        ItemKind::Struct(t) => ItemKind::Struct(named(t)),
        ItemKind::TypeAlias(a) => match &a.ty.kind {
            TypeExprKind::Function { .. }
            | TypeExprKind::GenericFunction { .. }
            | TypeExprKind::Named { .. } => kind.clone(),
            _ => return None,
        },
        ItemKind::Interface(d) if !d.call_sigs.is_empty() => kind.clone(),
        ItemKind::Var(v) if exported && v.kind == ast::VarKind::Const => {
            v.init.as_ref().filter(|e| may_be_key(e))?;
            kind.clone()
        }
        ItemKind::ExternFn(_) | ItemKind::Interface(_) | ItemKind::Var(_) | ItemKind::Enum(_) => {
            return None
        }
    })
}

/// Class or struct `t` by its name alone.
fn named(t: &ast::TypeDecl) -> ast::TypeDecl {
    ast::TypeDecl {
        name: t.name.clone(),
        generics: vec![],
        extends: None,
        implements: vec![],
        fields: vec![],
        constructor: None,
        ctor_visibility: t.ctor_visibility,
        methods: vec![],
        is_abstract: t.is_abstract,
        c_type: t.c_type,
        c_struct: t.c_struct,
        decorators: vec![],
    }
}

/// The methods of a class that have overloads, without bodies.
fn overloaded(methods: &[ast::Method]) -> Vec<ast::Method> {
    (methods.iter())
        .filter(|m| !m.decl.overloads.is_empty())
        .map(|m| {
            let mut m = m.clone();
            m.decl.body.stmts.clear();
            m
        })
        .collect()
}

/// May `init` be a constant's string or registry symbol (`velt_sema`'s `global_this::keys`
/// `const_key`)? A superset: a string, a call (`Symbol.for("k")`, and `satisfies`, which the
/// parser writes as one), or a cast of either.
fn may_be_key(init: &ast::Expr) -> bool {
    use ast::ExprKind as E;
    match &init.kind {
        E::Lit(ast::Lit::Str(_)) | E::Call { .. } => true,
        E::Template { exprs, .. } => exprs.is_empty(),
        E::Paren(x) | E::Cast { expr: x, .. } => may_be_key(x),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wanted::has_effects;
    use velt_common::FileId;

    fn parse(src: &str) -> ast::Module {
        let (module, diags) = velt_syntax::parse_file(FileId(0), src);
        assert!(diags.is_empty(), "{diags:?}");
        module
    }

    /// Each declaration's first line as the skeleton keeps it, in order.
    fn kept_of(src: &str) -> Vec<String> {
        (skeleton(&parse(src)).items.iter())
            .map(|i| src[i.span.lo as usize..i.span.hi as usize].to_string())
            .map(|s| s.lines().next().unwrap_or_default().to_string())
            .collect()
    }

    #[test]
    fn a_skeleton_keeps_what_the_check_reads_of_a_std_module() {
        let src = "import { a } from \"velt/a\";\n\
             export { b } from \"velt/b\";\n\
             export function plain(x: i64): i64 { return x; }\n\
             export function over(x: i64): i64;\n\
             export function over(x: string): string;\n\
             export function over(x: i64 | string): i64 | string { return x; }\n\
             export unsafe function raw(): void {}\n\
             declare function velt_test_x(): void;\n\
             export class C { x: i64 = 1; m(): i64 { return this.x; } }\n\
             export class O extends C { n(x: i64): i64; n(x: string): string; n(x: i64 | string): i64 | string { return x; } }\n\
             export interface Plain { x: i64; }\n\
             export interface Called { (x: i64): i64; }\n\
             export type F = (x: i64) => i64;\n\
             export type Same = Plain;\n\
             export type U = i64 | string;\n\
             export const KEY = \"key\";\n\
             const LOCAL = \"local\";\n\
             export const N = 1;\n\
             export enum E { A }\n";
        let heads: Vec<String> = kept_of(src);
        let says = |w: &str| heads.iter().any(|h| h.contains(w));
        for kept in [
            "velt/a", "velt/b", "over", "raw", "class C", "Called", "F =", "Same", "KEY",
        ] {
            assert!(says(kept), "{kept} in {heads:?}");
        }
        for left in [
            "plain",
            "velt_test_x",
            "interface Plain",
            "U =",
            "LOCAL",
            "N =",
            "enum E",
        ] {
            assert!(!says(left), "{left} in {heads:?}");
        }
        for item in &skeleton(&parse(src)).items {
            match &item.kind {
                ItemKind::Function(f) => assert!(f.body.stmts.is_empty()),
                ItemKind::Class(c) => {
                    assert!(c.fields.is_empty() && c.methods.len() <= 1);
                    let o = c.name.name == "O";
                    assert_eq!((c.methods.len() == 1, c.extends.is_some()), (o, o));
                    assert!(c.methods.iter().all(|m| m.decl.body.stmts.is_empty()));
                }
                _ => {}
            }
            if let ItemKind::Function(f) = &item.kind {
                let sigs = if f.sig.name.name == "over" { 2 } else { 0 };
                assert_eq!(f.overloads.len(), sigs);
            }
        }
    }

    /// The loader decides from a skeleton what it decides from the parse.
    #[test]
    fn a_skeleton_has_the_effects_of_its_module() {
        for src in [
            "extend u64x2 { lane(i: i64): u64 { return 0; } }\n",
            "import \"velt/simd/sha\";\n",
            "declare global { interface Window { x: i64; } }\n",
            "let x = 1;\nconsole.log(x);\n",
            "import { a } from \"./a\";\nexport function f(): i64 { return 1; }\n",
            "export { Deque } from \"velt/collections/deque\";\n",
            "export class C {}\nexport const n = 1;\n",
        ] {
            let module = parse(src);
            assert_eq!(
                has_effects(&skeleton(&module)),
                has_effects(&module),
                "{src}"
            );
        }
    }

    /// Every file of the standard library: the same effects and imports, and a skeleton that
    /// decodes as it was.
    #[test]
    fn std_s_skeletons_load_as_its_files_do() {
        let std = crate::std_root().expect("std");
        let mut pending = vec![std];
        let (mut files, mut whole, mut kept) = (0, 0, 0);
        while let Some(dir) = pending.pop() {
            for path in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
                if path.is_dir() {
                    pending.push(path);
                    continue;
                }
                let name = path.to_string_lossy().into_owned();
                if !name.ends_with(".velt") || name.ends_with(".test.velt") {
                    continue;
                }
                let src = std::fs::read_to_string(&path).unwrap();
                let module = velt_syntax::parse_file(FileId(1), &src).0;
                let skel = skeleton(&module);
                assert_eq!(has_effects(&skel), has_effects(&module), "{name}");
                let bytes = velt_syntax::encode_module(&skel, FileId(1));
                let back = velt_syntax::decode_module(&bytes, FileId(1)).expect("decodes");
                assert_eq!(velt_syntax::dump(&back), velt_syntax::dump(&skel), "{name}");
                files += 1;
                kept += bytes.len();
                whole += velt_syntax::encode_module(&module, FileId(1)).len();
            }
        }
        assert!(files > 500, "{files} files");
        eprintln!("{files} files, {whole} bytes parsed, {kept} as skeletons");
        assert!(kept * 2 < whole, "{kept} of {whole} bytes");
    }
}
