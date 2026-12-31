//! What a function that may run again depends on (`velt_sema::repeats`, a study).

#[path = "../common/mod.rs"]
mod common;
mod random;

use std::path::Path;

use common::programs::{load_file, load_src_at, repo_root, Loaded};
use velt_common::Span;
use velt_sema::repeats::{analyse, Again, Deps, Places, Promises, Repeated};
use velt_syntax::ast::{self, JsxAttr, JsxAttrName, JsxAttrValue, JsxChild, JsxElement};
use velt_syntax::visit::{walk_expr, walk_module, Visit};

/// The values written in the TSX of a module, but handlers and keys.
struct Values(Vec<Span>);

impl Values {
    /// A choice between elements is asked by what decides it, a list of them by what it is made
    /// over: the elements have values of their own.
    fn value(&mut self, e: &ast::Expr) {
        use ast::{BinaryOp, ExprKind as E};
        match &e.kind {
            E::Paren(x) => self.value(x),
            E::Jsx(_) => {}
            E::Cond { cond, then, els } if shows(then) || shows(els) => {
                self.0.push(bare(cond).span);
                self.value(then);
                self.value(els);
            }
            E::Binary {
                op: BinaryOp::And | BinaryOp::Or,
                lhs,
                rhs,
            } if shows(rhs) => {
                self.0.push(bare(lhs).span);
                self.value(rhs);
            }
            E::Call { callee, args, .. } if args.iter().any(shows) => match &callee.kind {
                E::Member { object, prop, .. } if prop.name == "map" => self.0.push(bare(object).span),
                _ => self.0.push(e.span),
            },
            _ => self.0.push(e.span),
        }
    }

    fn element(&mut self, e: &JsxElement) {
        for a in &e.attrs {
            let JsxAttr::Named { name, value, .. } = a else {
                continue;
            };
            let on = matches!(name, JsxAttrName::Ident(i) if i.name == "key" || i.name.starts_with("on"));
            match value {
                Some(JsxAttrValue::Expr { expr, .. }) if !on => self.value(expr),
                Some(JsxAttrValue::Element(e)) => self.element(e),
                _ => {}
            }
        }
        for c in &e.children {
            match c {
                JsxChild::Expr { expr: Some(x), .. } => self.value(x),
                JsxChild::Element(e) => self.element(e),
                _ => {}
            }
        }
    }
}

fn bare(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        ast::ExprKind::Paren(x) => bare(x),
        _ => e,
    }
}

/// Does TSX stand in `e`?
fn shows(e: &ast::Expr) -> bool {
    struct Found(bool);
    impl<'a> Visit<'a> for Found {
        fn expr(&mut self, e: &'a ast::Expr) {
            self.0 |= matches!(e.kind, ast::ExprKind::Jsx(_));
        }
    }
    let mut found = Found(false);
    walk_expr(e, &mut found);
    found.0
}

impl<'a> Visit<'a> for Values {
    fn expr(&mut self, e: &'a ast::Expr) {
        if let ast::ExprKind::Jsx(j) = &e.kind {
            self.element(j);
        }
    }
}

fn promises(again: &[(&str, usize, bool)], places: &[(&str, &[&str])]) -> Promises {
    Promises {
        again: (again.iter())
            .map(|(f, param, result)| Again {
                function: f.to_string(),
                param: *param,
                result: *result,
            })
            .collect(),
        places: (places.iter())
            .map(|(c, ms)| Places {
                class: c.to_string(),
                members: ms.iter().map(|m| m.to_string()).collect(),
            })
            .collect(),
    }
}

/// The functions of `l`'s program that may run again, with the values in their TSX.
fn repeated(l: &Loaded, promises: &Promises) -> Vec<Repeated> {
    let (p, d) = l.check();
    assert!(d.iter().all(|d| !d.is_error()), "{}", l.render(&d));
    let mut values = Values(vec![]);
    for m in l.modules.iter().filter(|m| !m.is_std) {
        walk_module(&m.ast, &mut values);
    }
    values.0.sort_by_key(|s| (s.file.0, s.lo, s.hi));
    values.0.dedup();
    analyse(&p.expect("a program"), promises, &values.0)
}

fn text<'a>(l: &'a Loaded, s: &Span) -> &'a str {
    &l.sm.get(s.file).src[s.lo as usize..s.hi as usize]
}

fn list(xs: &std::collections::BTreeSet<String>) -> String {
    xs.iter().cloned().collect::<Vec<_>>().join(", ")
}

fn say(d: &Deps) -> String {
    let mut out = format!("[{}]", list(&d.places));
    if !d.loose.is_empty() {
        out += &format!(" loose: {}", list(&d.loose));
    }
    if !d.unknown.is_empty() {
        out += &format!(" unknown: {}", list(&d.unknown));
    }
    out
}

fn report(l: &Loaded, all: &[Repeated]) -> String {
    let mut out = String::new();
    for r in all {
        let at = l.sm.get(r.span.file);
        let line = at.src[..r.span.lo as usize].matches('\n').count() + 1;
        out += &format!("{}:{line}", at.path.display());
        if !r.whole.is_empty() {
            out += &format!(" WHOLE: {}", list(&r.whole));
        }
        out += "\n";
        for (s, d) in &r.values {
            let t = text(l, s).split_whitespace().collect::<Vec<_>>().join(" ");
            let t: String = t.chars().take(60).collect();
            out += &format!("  {t} -> {}\n", say(d));
        }
    }
    out
}

/// The app of the study, model B, as the server's half of its library has it: the files as they
/// are, with the package's name replaced by its path (this loader knows no packages).
fn app() -> Loaded {
    let from = repo_root().join("poc/ui-ssr/b");
    let dir = std::env::temp_dir().join(format!("velt-repeats-{}", std::process::id()));
    let copy = |from: &Path, to: &Path, up: &str| {
        std::fs::create_dir_all(to).unwrap();
        for f in std::fs::read_dir(from).unwrap().flatten() {
            let path = f.path();
            if !path.is_file() {
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            let src = match up {
                "" => src,
                _ => format!("// @jsxImportSource {up}\n{src}").replace("\"ui\"", &format!("\"{up}/lib\"")),
            };
            let name = path.file_stem().unwrap().to_string_lossy();
            std::fs::write(to.join(format!("{name}.velt")), src).unwrap();
        }
    };
    copy(&from.join("ui/src"), &dir.join("ui"), "");
    copy(&from.join("app/src"), &dir.join("app"), "../ui");
    copy(&from.join("app/src/pages"), &dir.join("app/pages"), "../../ui");
    std::fs::write(
        dir.join("main.velt"),
        "// @jsxImportSource ./ui\n// (Loads RegExp, for the literals.)\nimport { App } from \"./app/App\";\nimport { Cx, renderNow } from \"./ui/render\";\n\
         function main() { console.log(renderNow(<App />, new Cx())); }\n",
    )
    .unwrap();
    let l = load_file(&dir.join("main.velt"));
    let _ = std::fs::remove_dir_all(&dir);
    l
}

fn of_the_app() -> Promises {
    promises(
        &[("component", 0, true), ("writeComponent", 0, true)],
        &[
            ("Signal", &["value"]),
            ("Computed", &["value"]),
            ("Loaded", &["value", "failed"]),
            ("Late", &["value", "failed"]),
        ],
    )
}

#[test]
fn the_app_of_the_study() {
    let l = app();
    let all = repeated(&l, &of_the_app());
    println!("{}", report(&l, &all));
    let values: Vec<&Deps> = all.iter().flat_map(|r| r.values.iter().map(|(_, d)| d)).collect();
    let known = values.iter().filter(|d| d.unknown.is_empty() && d.loose.is_empty()).count();
    let whole = all.iter().filter(|r| !r.whole.is_empty()).count();
    println!("{} functions, {whole} whole; {} values, {known} known", all.len(), values.len());
}

#[test]
fn nothing_is_looked_at_without_a_promise() {
    let l = load_src_at(&repo_root().join("tests/inline/main.velt"), "function main() { console.log(1); }");
    assert!(repeated(&l, &Promises::default()).is_empty());
}
