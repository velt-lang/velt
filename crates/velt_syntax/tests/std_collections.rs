//! Std's files that a program can give a `Map` or `Set` of types they name themselves are those of
//! `velt_common::own_collections` (#7501): in any other, sema takes a call on such a collection for
//! one on std's own, and what a subclass of the program throws there passes over its `catch`.

mod common;

use std::path::{Path, PathBuf};

use common::*;
use velt_common::own_collections::takes_collections;
use velt_syntax::visit::{walk_type_expr, Visit};

/// Those of std's internal modules, which a program can't import, that hold only what std made. A new
/// one goes here when no value a program gives std can reach it, and else in `TAKES_COLLECTIONS`.
const INTERNAL: [&str; 8] = [
    "std/collections/set::unknownSetOut",
    "std/encoding/json/reader::Reader.ends",
    "std/encoding/json/tree_object::TreeObject.index",
    "std/lang/hooks/adapt::unknownMapOut",
    "std/net/fd_pool::take",
    "std/net/http/fetch/client/h2/session::ClientSession.streams",
    "std/test/timed::runTimed",
    "std/test/timed::started",
];

fn std_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        if p.is_dir() {
            std_files(&p, out);
        } else if name.ends_with(".velt") && !name.contains(".test.") {
            out.push(p);
        }
    }
}

/// Finds a `Map` or `Set` type that mentions none of the type parameters `params`.
struct Concrete<'p> {
    params: &'p [String],
    found: bool,
}

impl<'a> Visit<'a> for Concrete<'_> {
    fn ty(&mut self, t: &'a TypeExpr) {
        let TypeExprKind::Named { path, args } = &t.kind else {
            return;
        };
        let name = path.last().map_or("", |p| p.name.as_str());
        if !["Map", "Set", "ReadonlyMap", "ReadonlySet"].contains(&name) || args.is_empty() {
            return;
        }
        let mut named = Mentions(self.params, false);
        args.iter().for_each(|a| walk_type_expr(a, &mut named));
        self.found |= !named.1;
    }
}

struct Mentions<'p>(&'p [String], bool);

impl<'a> Visit<'a> for Mentions<'_> {
    fn ty(&mut self, t: &'a TypeExpr) {
        if let TypeExprKind::Named { path, .. } = &t.kind {
            self.1 |= matches!(&path[..], [p] if self.0.contains(&p.name));
        }
    }
}

fn names(generics: &[GenericParam]) -> Vec<String> {
    generics.iter().map(|g| g.name.name.clone()).collect()
}

fn concrete(t: &TypeExpr, params: &[String]) -> bool {
    let found = false;
    let mut c = Concrete { params, found };
    walk_type_expr(t, &mut c);
    c.found
}

/// The declarations of `m` that a caller hands such a collection to: `name` of the function, of
/// `Class.method`, or of an exported type and its field.
fn takers(m: &Module) -> Vec<String> {
    let mut out = vec![];
    let sig = |s: &FnSig, owner: &str, outer: &[String], out: &mut Vec<String>| {
        let params = [outer, &names(&s.generics)].concat();
        if s.params.iter().any(|p| concrete(&p.ty, &params)) {
            out.push(format!("{owner}{}", s.name.name));
        }
    };
    let field = |f: &Field, owner: &str, outer: &[String], out: &mut Vec<String>| {
        if !f.is_private && !f.is_protected && concrete(&f.ty, outer) {
            out.push(format!("{owner}{}", f.name.name));
        }
    };
    for item in &m.items {
        match &item.kind {
            ItemKind::Function(f) => sig(&f.sig, "", &[], &mut out),
            ItemKind::Class(c) | ItemKind::Struct(c) => {
                let (owner, outer) = (format!("{}.", c.name.name), names(&c.generics));
                let exported = c.fields.iter().filter(|_| item.exported);
                exported.for_each(|f| field(f, &owner, &outer, &mut out));
                let methods = c.methods.iter().map(|m| &m.decl);
                for f in methods.chain(&c.constructor) {
                    sig(&f.sig, &owner, &outer, &mut out);
                }
            }
            ItemKind::Interface(i) => {
                let (owner, outer) = (format!("{}.", i.name.name), names(&i.generics));
                i.fields
                    .iter()
                    .for_each(|f| field(f, &owner, &outer, &mut out));
                for m in &i.methods {
                    sig(&m.sig, &owner, &outer, &mut out);
                }
            }
            ItemKind::TypeAlias(a) if item.exported && concrete(&a.ty, &names(&a.generics)) => {
                out.push(a.name.name.clone());
            }
            ItemKind::Extend(e) => {
                let outer = names(&e.generics);
                e.methods
                    .iter()
                    .for_each(|m| sig(&m.decl.sig, "", &outer, &mut out));
            }
            _ => {}
        }
    }
    out
}

#[test]
fn std_takes_a_program_s_collection_only_where_it_is_said() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let (mut files, mut found, mut listed) = (vec![], vec![], 0);
    std_files(&root, &mut files);
    files.sort();
    for f in &files {
        let at = f.strip_prefix(&root).unwrap().with_extension("");
        let at = format!("std/{}", at.to_string_lossy().replace('\\', "/"));
        let (m, _) = parse(&std::fs::read_to_string(f).unwrap());
        for name in takers(&m) {
            if takes_collections(&at) {
                listed += 1;
            } else {
                found.push(format!("{at}::{name}"));
            }
        }
    }
    assert!(
        listed > 0 && files.len() > 100,
        "{listed} in {} files",
        files.len()
    );
    assert_eq!(
        found, INTERNAL,
        "a file whose collection may be the program's belongs in `TAKES_COLLECTIONS`"
    );
}
