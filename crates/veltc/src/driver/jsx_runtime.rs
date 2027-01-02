//! JSX of a package that names no JSX runtime, although a package it depends on has one: it is
//! compiled for `velt/jsx`, and what is wrong then are the types of every element, many errors none
//! of which says why (docs/internals/contracts/jsx.md "Choosing the provider").
//!
//! Such JSX may well be meant for `velt/jsx`, so nothing is guessed: a program that has errors is
//! checked once more with the runtime that a dependency has. When that takes errors away, one that
//! says what to write in package.velt stands first, and those that went are not shown.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use velt_common::{Diagnostic, SourceMap, Span};
use velt_loader::{Loaded, PackageResolver};
use velt_sema::SourceModule;
use vpm::PackageGraph;

use super::{recover, BuildOptions, CheckScope, Session};

/// The most dependencies whose runtime is tried.
const MAX_TRIED: usize = 3;

/// A package's first JSX that takes the default runtime, for want of another.
struct Unnamed {
    package: String,
    root: PathBuf,
    file: PathBuf,
    span: Span,
}

/// Looks at the errors the check of `loaded` gave `sess`.
pub(super) fn settle(sess: &mut Session, opts: &BuildOptions, scope: &CheckScope, loaded: &Loaded) {
    if sess.generator_build || sess.second_look || !sess.has_errors() {
        return;
    }
    let Some(graph) = opts.packages.as_ref() else {
        return;
    };
    let Some(jsx) = unnamed(&sess.sm, graph, &loaded.modules) else {
        return;
    };
    let errors = errors_of(sess);
    // The fewest errors with one of the runtimes there are.
    let mut best: Option<(String, HashSet<String>)> = None;
    for name in runtimes(
        (&sess.sm, graph),
        &loaded.modules,
        &jsx,
        opts.target.as_deref(),
    ) {
        let Some(left) = errors_with(opts, scope, &jsx, &name) else {
            continue;
        };
        let fewest = best.as_ref().map_or(errors.len(), |(_, left)| left.len());
        if left.len() < fewest {
            best = Some((name, left));
        }
    }
    let Some((name, left)) = best else {
        return;
    };
    let before = sess.diagnostics.len();
    let sm = &sess.sm;
    let mut first = None;
    (sess.diagnostics).retain(|d| {
        let text = d.is_error().then(|| d.render(sm));
        let gone = text.filter(|t| !left.contains(t));
        let stays = gone.is_none();
        first = first.take().or(gone);
        stays
    });
    if let Some(first) = first {
        let gone = before - sess.diagnostics.len();
        let first = first.lines().next().unwrap_or_default();
        sess.diagnostics.insert(0, said(&jsx, &name, gone, first));
        sess.checked_twice = true;
    }
}

/// The error for `gone` ones that naming the runtime takes away. The `first` of them is told: a runtime
/// that takes any props takes away a real mistake in JSX that is meant for `velt/jsx` too.
fn said(jsx: &Unnamed, name: &str, gone: usize, first: &str) -> Diagnostic {
    let not_shown = match gone {
        1 => format!("this takes away one error: {first}"),
        _ => format!("this takes away {gone} errors, which are not shown; the first: {first}"),
    };
    let message = format!(
        "`{}` names no JSX runtime in its package.velt, so this is compiled for `velt/jsx`; its dependency `{name}` has one",
        jsx.package
    );
    Diagnostic::error(message, jsx.span)
        .with_note(format!(
            "add `jsx: {{ importSource: \"{name}\" }}` to package.velt"
        ))
        .with_note(not_shown)
        .with_note(
            "for JSX that is meant for `velt/jsx`, add `jsx: { importSource: \"velt/jsx\" }`",
        )
}

fn errors_of(sess: &Session) -> HashSet<String> {
    let errors = sess.diagnostics.iter().filter(|d| d.is_error());
    errors.map(|d| d.render(&sess.sm)).collect()
}

/// What the editor says above the errors of the document `modules[root]`: which runtime its JSX is
/// compiled for, and that a dependency has another. It doesn't check the document again to see whether
/// they come from that, so it is no error and hides none.
pub(crate) fn note(
    sm: &SourceMap,
    graph: &PackageGraph,
    modules: &[SourceModule],
    root: usize,
) -> Option<Diagnostic> {
    let document = modules.get(root)?;
    let jsx = unnamed(sm, graph, std::slice::from_ref(document))?;
    let name = runtimes((sm, graph), modules, &jsx, None)
        .into_iter()
        .next()?;
    let message = format!(
        "`{}` names no JSX runtime in its package.velt, so this is compiled for `velt/jsx`; its dependency `{name}` has one, which `jsx: {{ importSource: \"{name}\" }}` chooses",
        jsx.package
    );
    let mut note = Diagnostic::warning(message, jsx.span);
    note.severity = velt_common::Severity::Note;
    Some(note)
}

/// The first JSX of `modules` in a package's file that names no runtime, in a package that names none.
fn unnamed(sm: &SourceMap, graph: &PackageGraph, modules: &[SourceModule]) -> Option<Unnamed> {
    let default = concat!(velt_common::std_module!(jsx), "/jsx-runtime");
    modules.iter().find_map(|m| {
        if m.is_std
            || m.jsx_runtime.as_deref() != Some(default)
            || m.ast.jsx_import_source.is_some()
        {
            return None;
        }
        let file = &sm.get(m.file).path;
        let package = graph.enclosing_package(file)?;
        if package.jsx_import_source.is_some() {
            return None;
        }
        Some(Unnamed {
            package: package.name.clone(),
            root: package.root.clone(),
            file: file.clone(),
            span: velt_loader::first_jsx(&m.ast)?,
        })
    })
}

/// The dependencies of the package of `jsx` that have a JSX runtime, those it imports first: Velt
/// packages, and npm packages it imports or a git dependency provides.
fn runtimes(
    (sm, graph): (&SourceMap, &PackageGraph),
    modules: &[SourceModule],
    jsx: &Unnamed,
    target: Option<&str>,
) -> Vec<String> {
    let own = |file: &Path| graph.enclosing_package(file).filter(|p| p.root == jsx.root);
    let Some(package) = own(&jsx.file) else {
        return vec![];
    };
    let mut names: Vec<String> = vec![];
    for m in modules.iter().filter(|m| !m.is_std) {
        let file = &sm.get(m.file).path;
        if own(file).is_none() {
            continue;
        }
        for (spec, _) in m.imports.iter() {
            let npm = || vpm::npm::split_specifier(spec).map(|(name, _)| name.to_string());
            names.extend(graph.declared(file, spec).or_else(npm));
        }
    }
    names.extend(package.dependencies.keys().cloned());
    names.extend(package.npm.keys().cloned());
    let std = velt_loader::std_root();
    let packages = Some(graph as &dyn PackageResolver);
    let mut seen = BTreeSet::new();
    (names.into_iter())
        .filter(|name| seen.insert(name.clone()) && !velt_common::std_modules::is_std(name))
        .filter(|name| {
            let spec = format!("{name}/jsx-runtime");
            velt_loader::resolve_module(&spec, &jsx.file, std.as_deref(), packages, target)
                .is_some()
        })
        .take(MAX_TRIED)
        .collect()
}

/// The errors of the program when the package of `jsx` takes its runtime from `name`; `None` when it
/// can't be checked so.
fn errors_with(
    opts: &BuildOptions,
    scope: &CheckScope,
    jsx: &Unnamed,
    name: &str,
) -> Option<HashSet<String>> {
    let mut opts = opts.clone();
    (opts.packages.as_mut()?).set_jsx_import_source(&jsx.root, name);
    let scope = CheckScope {
        prebuilt: false,
        preload: vec![],
        ..scope.whole.as_deref().unwrap_or(scope).clone()
    };
    let mut sess = Session::new();
    // The JSX of another package that names no runtime keeps its errors here: they are its own to tell.
    sess.second_look = true;
    match recover::check_recovering(&mut sess, &opts, &scope) {
        Ok(()) | Err(super::BuildError::Diagnostics) => Some(errors_of(&sess)),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::driver::{check_with, compile_to_vir, BuildOptions, CheckScope, Session};

    const RUNTIME: &str = r#"export type VNode = { type: string | Function; props: Record<string, any> };
declare global {
  namespace JSX {
    type Element = VNode;
    interface IntrinsicElements { box: { label?: string; children?: any }; }
    interface ElementChildrenAttribute { children: {}; }
  }
}
export function jsx(type: string | Function, props: { [key: string]: any } | null, key?: string): VNode {
  return { type, props: props ?? {} };
}
"#;
    const PAGE: &str = r#"function Row({ name }: { name: string }) {
  return <box label={name} />;
}
export function page(title: string) {
  return <box label={title}><Row name="a" /></box>;
}
"#;
    const MAIN: &str = "import { page } from \"./page\";\nconsole.log(page(\"a\").props.label);\n";
    const HINT: &str = "`app` names no JSX runtime in its package.velt, so this is compiled for `velt/jsx`; its dependency `ui` has one";

    /// The program `files` of the package `app`, which depends on `ui`, a JSX runtime, by its path or
    /// (`npm`) as an npm package.
    struct App {
        tmp: tempfile::TempDir,
        opts: BuildOptions,
    }

    fn app(files: &[(&str, &str)], npm: bool) -> App {
        let tmp = tempfile::tempdir().unwrap();
        let write = |file: &str, text: &str| {
            let path = tmp.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("ui/src/jsx-runtime.ts", RUNTIME);
        write(
            "ui/package.json",
            r#"{ "name": "ui", "exports": { "./jsx-runtime": "./src/jsx-runtime.ts" } }"#,
        );
        for (file, text) in files {
            write(&format!("app/src/{file}"), text);
        }
        let ui = BTreeMap::from([("ui".to_string(), tmp.path().join("ui"))]);
        let mut graph = vpm::PackageGraph::default();
        let root = tmp.path().join("app");
        if npm {
            graph.add("app", &root, BTreeMap::new()).npm = ui;
        } else {
            graph.add("app", &root, ui);
            graph.add("ui", &tmp.path().join("ui"), BTreeMap::new());
        }
        let opts = BuildOptions {
            input: root.join("src/main.velt"),
            packages: Some(graph),
            ..Default::default()
        };
        App { tmp, opts }
    }

    impl App {
        fn errors(&self) -> Vec<String> {
            let mut sess = Session::new();
            let _ = check_with(&mut sess, &self.opts, &CheckScope::default());
            let errors = sess.diagnostics.iter().filter(|d| d.is_error());
            errors.map(|d| d.message.clone()).collect()
        }

        fn takes_runtime_from(&mut self, source: &str) {
            let root = self.tmp.path().join("app");
            let graph = self.opts.packages.as_mut().unwrap();
            graph.set_jsx_import_source(&root, source);
        }
    }

    /// One error stands for all that the missing setting brings; with the setting there is none.
    #[test]
    fn the_runtime_a_dependency_has_is_named_once() {
        for npm in [false, true] {
            let mut app = app(&[("main.velt", MAIN), ("page.tsx", PAGE)], npm);
            assert_eq!(app.errors(), [HINT], "npm: {npm}");
            // A build says the same, at the first JSX.
            let mut sess = Session::new();
            assert!(compile_to_vir(&mut sess, &app.opts).is_err());
            let said = sess.render_diagnostics();
            assert!(said.contains("page.tsx:2:10: error: `app` names"), "{said}");
            assert!(
                said.contains("add `jsx: { importSource: \"ui\" }`"),
                "{said}"
            );
            assert!(
                said.contains("errors, which are not shown; the first: "),
                "{said}"
            );
            app.takes_runtime_from("ui");
            assert_eq!(app.errors(), [""; 0], "npm: {npm}");
            // The default, asked for: its own errors.
            app.takes_runtime_from("velt/jsx");
            let errors = app.errors();
            assert!(
                errors.len() > 1 && !errors.contains(&HINT.to_string()),
                "{errors:#?}"
            );
        }
    }

    #[test]
    fn errors_that_have_nothing_to_do_with_it_stay() {
        let other = "export const n: number = \"s\";\n";
        let main = format!("import \"./other\";\n{MAIN}");
        let files = [
            ("main.velt", &*main),
            ("page.tsx", PAGE),
            ("other.velt", other),
        ];
        let errors = app(&files, false).errors();
        assert_eq!(errors, [HINT, "mismatched types"]);
        // So does a syntax error, with which the others are checked past it.
        let broken = [
            ("main.velt", &*main),
            ("page.tsx", PAGE),
            ("other.velt", "let = ;\n"),
        ];
        let errors = app(&broken, false).errors();
        assert_eq!(errors[0], HINT, "{errors:#?}");
        assert!(errors.len() > 1, "{errors:#?}");
    }

    /// JSX that is meant for `velt/jsx`, beside a dependency that has a runtime too, is as before.
    #[test]
    fn jsx_for_the_default_runtime_keeps_its_errors() {
        let page =
            "export function page(title: string) {\n  return <p class=\"x\">{title}</p>;\n}\n";
        let good = [
            (
                "main.velt",
                "import { page } from \"./page\";\npage(\"a\");\n",
            ),
            ("page.tsx", page),
        ];
        assert_eq!(app(&good, false).errors(), [""; 0]);
        let bad = [
            ("main.velt", "import { page } from \"./page\";\npage(1);\n"),
            ("page.tsx", page),
        ];
        assert_eq!(app(&bad, false).errors(), ["mismatched types"]);
    }

    /// A runtime that takes any element with any props takes away a real mistake in JSX for `velt/jsx`:
    /// the error tells it.
    #[test]
    fn a_mistake_that_the_other_runtime_accepts_is_told() {
        let page = "export function page() {\n  return <p clas=\"x\">a</p>;\n}\n";
        let main = "import { page } from \"./page\";\npage();\n";
        let app = app(&[("main.velt", main), ("page.tsx", page)], false);
        let any = RUNTIME.replace(
            "interface IntrinsicElements { box: { label?: string; children?: any }; }",
            "interface IntrinsicElements { [name: string]: any; }",
        );
        assert_ne!(any, RUNTIME);
        std::fs::write(app.tmp.path().join("ui/src/jsx-runtime.ts"), any).unwrap();
        let mut sess = Session::new();
        let _ = check_with(&mut sess, &app.opts, &CheckScope::default());
        let said = sess.render_diagnostics();
        assert!(said.contains(HINT), "{said}");
        let told = said
            .lines()
            .find(|l| l.contains("this takes away one error: "));
        let told = told.unwrap_or_else(|| panic!("{said}"));
        assert!(
            told.contains("page.tsx:2:13: error: ") && told.contains("clas"),
            "{told}"
        );
    }

    /// Two packages that name no runtime: one is told, and the other's errors stay until it is mended.
    #[test]
    fn each_package_is_told_of_in_turn() {
        let main = format!("import {{ card }} from \"card\";\ncard();\n{MAIN}");
        let mut app = app(&[("main.velt", &*main), ("page.tsx", PAGE)], false);
        let card = app.tmp.path().join("card");
        std::fs::create_dir_all(card.join("src")).unwrap();
        let text = "export function card() {\n  return <box label=\"c\" />;\n}\n";
        std::fs::write(card.join("src/lib.tsx"), text).unwrap();
        let (root, ui) = (app.tmp.path().join("app"), app.tmp.path().join("ui"));
        let mut graph = vpm::PackageGraph::default();
        let ui = ("ui".to_string(), ui);
        let of_app = BTreeMap::from([ui.clone(), ("card".to_string(), card.clone())]);
        graph.add("app", &root, of_app);
        graph.add("ui", &ui.1, BTreeMap::new());
        graph.add("card", &card, BTreeMap::from([ui]));
        app.opts.packages = Some(graph);
        let hints = |errors: &[String]| -> Vec<bool> {
            errors
                .iter()
                .map(|e| e.contains("names no JSX runtime"))
                .collect()
        };
        let first = app.errors();
        assert!(hints(&first)[0], "{first:#?}");
        assert!(
            first.len() > 1 && !hints(&first)[1..].contains(&true),
            "{first:#?}"
        );
        app.takes_runtime_from("ui");
        let second = app.errors();
        assert_eq!(second.len(), 1, "{second:#?}");
        assert!(
            second[0].starts_with("`card` names no JSX runtime"),
            "{second:#?}"
        );
    }

    /// The editor's line: at the document's JSX, no error, and only where a runtime isn't named.
    #[test]
    fn the_editor_gets_a_note() {
        let mut app = app(&[("main.velt", MAIN), ("page.tsx", PAGE)], false);
        let note = |app: &App| {
            let mut sess = Session::new();
            let scope = CheckScope::default();
            let (loaded, _) =
                crate::driver::check_with_modules(&mut sess, &app.opts, &scope).unwrap();
            let at = |file: &str| {
                let is = |m: &velt_sema::SourceModule| sess.sm.get(m.file).path.ends_with(file);
                loaded.modules.iter().position(is).unwrap()
            };
            let graph = app.opts.packages.as_ref().unwrap();
            let of = |file| super::note(&sess.sm, graph, &loaded.modules, at(file));
            (of("page.tsx"), of("main.velt"))
        };
        let (page, main) = note(&app);
        let page = page.unwrap();
        assert!(
            page.message.starts_with(HINT) && !page.is_error(),
            "{page:?}"
        );
        assert!(main.is_none(), "it has no JSX: {main:?}");
        app.takes_runtime_from("velt/jsx");
        assert!(note(&app).0.is_none());
    }
}
