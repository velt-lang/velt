//! The program the compiler makes up for an entry of a package (#7066): it names each function the
//! entry exports, and those its calls take instead (`@variant`), so that a build of it compiles what a
//! program that uses the package will need. It runs never: only what its build leaves in the build cache
//! counts (`commands::warm_packages`).
//!
//! Its text imports the functions under names of its own (`r0`), and a variant, which no import can
//! name, as `r0$<variant>` (`velt_sema` `body/expr/made_up.rs`). Each is called in a function of its own as a
//! program calls it: a function used as a value gets its parameters another way, and is other code. An argument
//! is a value of the type the call wants, from a function that never returns one; where that is a function, it is
//! a closure, as programs write them there, and one that may fail where the type lets it: what a closure that
//! fails brings (the text of an error, what holds it) is what most programs have, and is counted for all. Nothing
//! in the text depends on the package's name but the one import.

use std::collections::BTreeSet;

use velt_sema::SourceModule;
use velt_syntax::ast::{ExprKind, FnDecl, FnSig, Item, ItemKind, Lit, TypeExpr, TypeExprKind};

/// So many functions of one entry at most, variants among them: each is compiled with all it calls.
pub(crate) const MOST_ROOTS: usize = 64;

/// A function an entry exports.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Root {
    /// What it is exported as.
    pub name: String,
    pub variants: Vec<String>,
    /// A call's type arguments and arguments, as text.
    pub call: String,
}

/// The functions of an entry the program names.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Roots {
    /// In the order of the exports.
    pub functions: Vec<Root>,
    /// How many there are more than [`MOST_ROOTS`].
    pub left_out: usize,
}

/// The functions module `entry` of `modules` exports, its own and those it passes on.
pub(crate) fn roots_of(modules: &[SourceModule], entry: &str) -> Roots {
    let mut found: Vec<Root> = vec![];
    exports(
        modules,
        entry,
        &mut BTreeSet::new(),
        &mut |name, function| {
            // `this` is a receiver, which no call here has.
            let callable = function.sig.this_param.is_none();
            if callable && !found.iter().any(|r| r.name == name) {
                found.push(Root {
                    name,
                    variants: variants_of(function),
                    call: call_of(&function.sig),
                });
            }
        },
    );
    let mut roots = Roots::default();
    let mut count = 0;
    for mut root in found {
        let room = MOST_ROOTS.saturating_sub(count);
        let all = 1 + root.variants.len();
        if room == 0 {
            roots.left_out += all;
            continue;
        }
        root.variants.truncate(room - 1);
        let taken = 1 + root.variants.len();
        count += taken;
        roots.left_out += all - taken;
        roots.functions.push(root);
    }
    roots
}

/// What follows the function's name in a call of one with the signature `sig`.
fn call_of(sig: &FnSig) -> String {
    let is_own = |name: &str| sig.generics.iter().any(|g| g.name.name == name);
    // A type parameter is most often what a callback throws; one with a bound has to meet it.
    let types: Vec<&str> = (sig.generics.iter())
        .map(|g| {
            if g.bounds.is_empty() {
                "Error"
            } else {
                "never"
            }
        })
        .collect();
    let args: Vec<String> = (sig.params.iter().filter(|p| !p.rest))
        .map(|p| argument(&p.ty, &is_own))
        .collect();
    let types = match types.is_empty() {
        true => String::new(),
        false => format!("<{}>", types.join(", ")),
    };
    format!("{types}({})", args.join(", "))
}

/// An argument of the type `ty` of a function whose own type parameters `is_own` tells.
fn argument(ty: &TypeExpr, is_own: &dyn Fn(&str) -> bool) -> String {
    let TypeExprKind::Function { ret, .. } = &ty.kind else {
        return "made()".into();
    };
    match promise_in(ret) {
        // Its promise may be rejected with what the caller chooses.
        Some(Some(TypeExprKind::Named { path, .. }))
            if path.len() == 1 && is_own(&path[0].name) =>
        {
            "async () => { await fails(); return made(); }".into()
        }
        Some(_) => "async () => made()".into(),
        None => "() => made()".into(),
    }
}

/// The error type written of a promise that `ty` is, or may be, if there is one.
fn promise_in(ty: &TypeExpr) -> Option<Option<&TypeExprKind>> {
    match &ty.kind {
        TypeExprKind::Named { path, args } if path.len() == 1 && path[0].name == "Promise" => {
            Some(args.get(1).map(|e| &e.kind))
        }
        TypeExprKind::Union(all) => all.iter().find_map(promise_in),
        _ => None,
    }
}

/// Calls `found` with each function `module` exports and the name it does so under.
fn exports(
    modules: &[SourceModule],
    module: &str,
    seen: &mut BTreeSet<String>,
    found: &mut dyn FnMut(String, &FnDecl),
) {
    if !seen.insert(module.to_string()) {
        return;
    }
    let Some(m) = modules.iter().find(|m| m.path == module) else {
        return;
    };
    let all = |item: &&Item| matches!(&item.kind, ItemKind::Import(i) if i.all);
    // What it names itself comes before a name that `export *` passes on.
    let (passed_on, named): (Vec<_>, Vec<_>) = m.ast.items.iter().partition(all);
    for item in named.into_iter().chain(passed_on) {
        match &item.kind {
            ItemKind::Function(f) if item.exported => found(f.sig.name.name.clone(), f),
            ItemKind::Import(import) if item.exported => {
                // A list without a source is of the module's own names.
                let from = match import.from.is_empty() {
                    true => Some(module),
                    false => target(m, &import.from),
                };
                let Some(from) = from else { continue };
                if import.all && import.namespace.is_none() {
                    exports(modules, from, seen, found);
                }
                for n in import.names.iter().filter(|n| !n.type_only) {
                    let name = &n.alias.as_ref().unwrap_or(&n.name).name;
                    if let Some(f) = function(modules, from, &n.name.name, 0) {
                        found(name.clone(), f);
                    }
                }
            }
            _ => {}
        }
    }
}

/// The function `name` of `module`, its own or one it imports or passes on.
fn function<'m>(
    modules: &'m [SourceModule],
    module: &str,
    name: &str,
    depth: usize,
) -> Option<&'m FnDecl> {
    /// More steps than this are a circle.
    const DEEPEST: usize = 32;
    let m = modules.iter().find(|m| m.path == module)?;
    if depth > DEEPEST {
        return None;
    }
    let own = (m.ast.items.iter()).find_map(|item| match &item.kind {
        ItemKind::Function(f) if f.sig.name.name == name => Some(f),
        _ => None,
    });
    own.or_else(|| {
        m.ast.items.iter().find_map(|item| {
            let ItemKind::Import(import) = &item.kind else {
                return None;
            };
            let from = target(m, &import.from)?;
            if import.all && import.namespace.is_none() {
                return function(modules, from, name, depth + 1);
            }
            let named = import
                .names
                .iter()
                .find(|n| n.alias.as_ref().unwrap_or(&n.name).name == name)?;
            function(modules, from, &named.name.name, depth + 1)
        })
    })
}

/// The module that `spec` in `m` is.
fn target<'m>(m: &'m SourceModule, spec: &str) -> Option<&'m str> {
    (m.imports.iter().find(|(s, _)| s == spec)).map(|(_, to)| to.as_str())
}

/// The functions `f`'s `@variant`s name, each once. Another decorator of that name gives names the
/// check then doesn't find.
fn variants_of(f: &FnDecl) -> Vec<String> {
    let mut names: Vec<String> = vec![];
    for d in &f.sig.decorators {
        let ExprKind::Call { callee, args, .. } = &d.expr.kind else {
            continue;
        };
        let called = match &callee.kind {
            ExprKind::Ident(id) => &id.name,
            ExprKind::Member { prop, .. } => &prop.name,
            _ => continue,
        };
        let first = args.first().map(|a| &a.kind);
        if let (true, Some(ExprKind::Lit(Lit::Str(plain)))) = (called == "variant", first) {
            if !names.contains(plain) {
                names.push(plain.clone());
            }
        }
    }
    names
}

/// The text of the program for the entry imported as `entry`; `None` where it would name nothing. With
/// `plain` only the first variant of a function that has some, which is the one its simplest calls take;
/// not the functions `without` names, as [`function_of`] gives them.
pub(crate) fn text(entry: &str, roots: &Roots, plain: bool, without: &[String]) -> Option<String> {
    if roots.functions.is_empty() {
        return None;
    }
    let mut imports = String::new();
    let mut calls = String::new();
    let mut starts = String::new();
    for (i, root) in roots.functions.iter().enumerate() {
        imports.push_str(&format!("  {} as r{i},\n", root.name));
        let variants = root.variants.iter().map(|v| format!("r{i}${v}"));
        let mut all: Vec<String> = variants.collect();
        match all.is_empty() {
            false if plain => all.truncate(1),
            _ => all.insert(0, format!("r{i}")),
        }
        for function in &all {
            let call = &root.call;
            let j = function.split_once('$').map_or("", |(_, v)| v);
            let name = match j {
                "" => root.name.clone(),
                variant => format!("{} ({variant})", root.name),
            };
            if without.contains(&name) {
                continue;
            }
            // One line each, with the package's name of it: an error says which of them it is of.
            calls.push_str(&format!(
                "async function u{i}_{j}() {{ await {function}{call}; }} // {name}\n"
            ));
            starts.push_str(&format!("    spawn(u{i}_{j}());\n"));
        }
    }
    Some(format!(
        "import {{\n{imports}}} from {entry:?};\n\nfunction made<T>(): T {{\n  while (true) {{}}\n}}\n\n\
         async function fails(): Promise<void, Error> {{\n  throw new Error(\"\");\n}}\n\n{calls}\n\
         function main() {{\n  if (process.argv.length > 99) {{\n{starts}  }}\n}}\n"
    ))
}

/// What the package calls the function that `line` of the program calls, if it is one of the calls: a
/// variant with its own name after it.
pub(crate) fn function_of(line: &str) -> Option<&str> {
    let call = line.strip_prefix("async function u")?;
    call.rsplit_once(" // ").map(|(_, name)| name)
}

/// The functions of `package`'s main entry, for a program `main` that `graph` has a place for. Nothing
/// is checked: the files the entry leads to are read.
pub(crate) fn of_entry(
    graph: &vpm::PackageGraph,
    main: &std::path::Path,
    package: &str,
) -> Result<Roots, String> {
    let mut sources = velt_common::SourceMap::default();
    let mut diags = velt_common::Diagnostics::default();
    let load = velt_loader::LoadOptions {
        packages: Some(graph),
        root_source: Some(format!("import * as p from {package:?};\n")),
        // The program made up is built in debug.
        development: true,
        ..Default::default()
    };
    let loaded = velt_loader::load_program(&mut sources, main, load, &mut diags)?;
    let root = &loaded.modules[loaded.root];
    let entry = target(root, package).ok_or("its main module can't be read")?;
    Ok(roots_of(&loaded.modules, entry))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The roots of the package `lib` with these modules, `lib.velt` the main one.
    fn roots(files: &[(&str, &str)]) -> Roots {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("lib");
        std::fs::create_dir_all(root.join("src")).unwrap();
        for (name, text) in files {
            std::fs::write(root.join("src").join(name), text).unwrap();
        }
        let app = dir.path().join("app");
        std::fs::create_dir_all(&app).unwrap();
        let mut graph = vpm::PackageGraph::default();
        let on = std::collections::BTreeMap::from([("lib".to_string(), root.clone())]);
        graph.add("", &app, on);
        graph.add("lib", &root, Default::default());
        of_entry(&graph, &app.join("main.velt"), "lib").unwrap()
    }

    #[test]
    fn every_exported_function_is_called_with_what_its_signature_wants() {
        let main = "export { inner as outer, NotAFunction } from \"./other\";
export * from \"./all\";
function hidden() {}
function listed(n: number) {}
export { listed };
@variant(\"plain\", { arg: 0, lacks: \"x\" }, { arg: 0, lacks: \"y\" })
@variant(\"plain\", { arg: 0, lacks: \"x\" })
@other(\"no\")
export async function serve<E, T extends object>(
  o: { x?: number; y?: number },
  f: (n: number) => string | Promise<string, E>,
  g: () => Promise<void>,
  h: (n: number) => string,
  ...more: T[]
) {}
async function plain<E, T extends object>() {}
export function method(this: string): string {
  return this;
}
export declare function there(): void;
";
        let other = "export function inner(a: string, b: string | null = null) {}
export class NotAFunction {}
";
        let all = "export function one() {}\nexport function serve() {}\n";
        let roots = roots(&[("lib.velt", main), ("other.velt", other), ("all.velt", all)]);
        let is = |name: &str| roots.functions.iter().find(|r| r.name == name).cloned();
        let names: Vec<&str> = roots.functions.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["outer", "listed", "serve", "one"]);
        assert_eq!(is("outer").unwrap().call, "(made(), made())");
        assert_eq!(is("listed").unwrap().call, "(made())");
        let serve = is("serve").unwrap();
        assert_eq!(serve.variants, ["plain"]);
        let fails = "async () => { await fails(); return made(); }";
        let args = format!("made(), {fails}, async () => made(), () => made()");
        assert_eq!(serve.call, format!("<Error, never>({args})"));
        assert_eq!(roots.left_out, 0);

        let text = |plain, without: &[String]| text("lib", &roots, plain, without).unwrap();
        let all = text(false, &[]);
        assert!(all.contains("r2<Error, never>(") && all.contains("r2$plain<Error, never>("));
        let plain = text(true, &[]);
        assert!(!plain.contains("r2<Error") && plain.contains("r2$plain<Error"));
        // A line is found again by the function it is, which is then left out.
        let line = all.lines().find(|l| l.contains("r2$plain")).unwrap();
        let name = function_of(line).unwrap().to_string();
        let less = text(false, std::slice::from_ref(&name));
        assert_eq!(name, "serve (plain)");
        assert!(!less.contains("r2$plain") && less.contains("r2<Error"));
        assert_eq!(all.lines().filter_map(function_of).count(), 5);
    }

    #[test]
    fn no_more_than_the_most_are_called() {
        let one = |i: usize| format!("export function f{i}() {{}}\n");
        let many: String = (0..MOST_ROOTS + 6).map(one).collect();
        let roots = roots(&[("lib.velt", &many)]);
        assert_eq!((roots.functions.len(), roots.left_out), (MOST_ROOTS, 6));
        assert!(roots_of(&[], "lib").functions.is_empty());
        assert_eq!(text("lib", &Roots::default(), false, &[]), None);
    }
}
