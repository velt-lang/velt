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
                E::Member { object, prop, .. } if prop.name == "map" => {
                    self.0.push(bare(object).span)
                }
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
                given: None,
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
                _ => format!("// @jsxImportSource {up}\n{src}")
                    .replace("\"ui\"", &format!("\"{up}/lib\"")),
            };
            let name = path.file_stem().unwrap().to_string_lossy();
            std::fs::write(to.join(format!("{name}.velt")), src).unwrap();
        }
    };
    copy(&from.join("ui/src"), &dir.join("ui"), "");
    copy(&from.join("app/src"), &dir.join("app"), "../ui");
    copy(
        &from.join("app/src/pages"),
        &dir.join("app/pages"),
        "../../ui",
    );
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
    let values: Vec<&Deps> = all
        .iter()
        .flat_map(|r| r.values.iter().map(|(_, d)| d))
        .collect();
    let known = values
        .iter()
        .filter(|d| d.unknown.is_empty() && d.loose.is_empty())
        .count();
    let whole = all.iter().filter(|r| !r.whole.is_empty()).count();
    println!(
        "{} functions, {whole} whole; {} values, {known} known",
        all.len(),
        values.len()
    );
}

#[test]
fn nothing_is_looked_at_without_a_promise() {
    let l = load_src_at(
        &repo_root().join("tests/inline/main.velt"),
        "function main() { console.log(1); }",
    );
    assert!(repeated(&l, &Promises::default()).is_empty());
}

/// A program with one component: `setup` before the function that may run again, `shown` in it.
fn one(module: &str, setup: &str, shown: &str) -> (String, Deps) {
    let lib = random::LIB
        .replace("export ", "")
        .replace("import type { Element } from \"velt/jsx\";", "");
    let src = format!(
        "// @jsxImportSource velt/jsx\nimport type {{ Element }} from \"velt/jsx\";\n{lib}\n{module}\n\
         type Props = {{ title: string; mark: Signal<number>; open?: Signal<boolean> }};\n\
         const C = component<Props>((props) => {{ {setup}\n return () => <p>{{{shown}}}</p>; }});\nfunction main() {{}}\n"
    );
    let l = load_src_at(&repo_root().join("tests/inline/main.velt"), &src);
    let all = repeated(
        &l,
        &promises(&[("component", 0, true)], &[("Signal", &["value"])]),
    );
    assert_eq!(all.len(), 1, "{src}");
    let whole = list(&all[0].whole);
    (whole, all[0].values[0].1.clone())
}

/// Each way to write into an object from somewhere else makes it one that may change; without
/// it, the same value is known to depend on nothing.
#[test]
fn an_object_some_code_writes_into_is_not_still() {
    let module = "class Rec implements HasN { n: number = 1; m: number = 2; f(): number { return 1; } }\ninterface HasN { n: number; f(): number }\ntype Pair = { a: number; b: number };\n";
    let quiet = one(module, "const r = new Rec();", "r.n");
    assert_eq!(quiet, (String::new(), Deps::default()));
    for (more, change) in [
        ("", "r.n = 2;"),
        ("", "r.n++;"),
        ("", "const o = r; o.n = 2;"),
        (
            "class Adds extends Rec { add(): void { this.n += 1; } }",
            "new Adds().add();",
        ),
        ("function bump(r: Rec): void { r.n += 1; }", "bump(r);"),
        (
            "function each(xs: Rec[]): void { for (const x of xs) x.n = 3; }",
            "each([r]);",
        ),
        ("", "[r].forEach((x) => { x.n = 2; });"),
        (
            "function set<T, K extends keyof T>(o: T, k: K, v: T[K]): void { o[k] = v; }",
            "set(r, \"n\", 2);",
        ),
        ("", "const a: any = r; a.n = 2;"),
        ("", "const h: HasN = r; h.n = 2;"),
        ("", "Object.assign(r, { n: 2 });"),
        ("", "({ a: r.n } = { a: 5 });"),
        ("", "[r.n, r.m] = [r.m, r.n];"),
        ("", "Reflect.set(r, \"n\", 2);"),
    ] {
        let setup = format!("const r = new Rec(); const go = () => {{ {change} }}; go();");
        let (whole, d) = one(&format!("{module}{more}"), &setup, "r.n");
        assert!(
            !d.loose.is_empty() || !d.unknown.is_empty() || !whole.is_empty(),
            "{change}: {}",
            say(&d)
        );
    }
    // By a type of the same fields.
    let (_, d) = one(
        module,
        "const r = { a: 1, b: 2 }; const p: Pair = r; const go = () => { p.a = 2; }; go();",
        "r.a",
    );
    assert!(!d.loose.is_empty(), "{}", say(&d));
    // Another field of it is still.
    let (_, d) = one(
        module,
        "const r = new Rec(); const go = () => { r.n = 2; }; go();",
        "r.m",
    );
    assert_eq!(d, Deps::default());
}

/// A list, a map or a set changed in place.
#[test]
fn a_list_some_code_changes_is_not_still() {
    let (_, d) = one("", "const xs = [1, 2];", "xs.length");
    assert_eq!(d, Deps::default());
    for change in [
        "xs.push(3);",
        "xs[0] = 5;",
        "xs.sort((a, b) => b - a);",
        "xs.length = 0;",
        "const ys = xs; ys.pop();",
        "((l: number[]) => { l.reverse(); })(xs);",
        "const a: any = xs; a.push(1);",
        "[xs[0], xs[1]] = [xs[1], xs[0]];",
    ] {
        let (_, d) = one(
            "",
            &format!("const xs = [1, 2]; const go = () => {{ {change} }}; go();"),
            "xs.join()",
        );
        assert!(!d.loose.is_empty(), "{change}: {}", say(&d));
    }
    let (_, d) = one(
        "",
        "const m = new Map<string, number>(); const go = () => { m.set(\"a\", 1); }; go();",
        "m.get(\"a\") ?? 0",
    );
    assert!(!d.loose.is_empty(), "{}", say(&d));
}

/// The ways real code gets at a place.
#[test]
fn a_place_is_known_by_its_path() {
    let module = "class Store { readonly count = signal(0); readonly sub = { deep: signal(1) }; }\n\
        class Panel { readonly count: Signal<number>; constructor(c: Signal<number>) { this.count = c; } label(): string { return `n ${this.count.value}`; } }\n\
        function text(s: Signal<number>): string { return `${s.value}`; }\n\
        function of(s: Store): Signal<number> { return s.count; }\n";
    for (setup, shown, places) in [
        ("const s = signal(0);", "s.value", "s.value"),
        ("", "props.mark.value", "props.mark, props.mark.value"),
        ("", "text(props.mark)", "props.mark, props.mark.value"),
        (
            "const st = new Store();",
            "st.sub.deep.value",
            "st.sub.deep.value",
        ),
        ("const st = new Store();", "of(st).value", "st.count.value"),
        (
            "const p = new Panel(signal(0));",
            "p.label()",
            "p.count.value",
        ),
        (
            "const all = [signal(1), signal(2)];",
            "all.map((s) => s.value).join()",
            "all[].value",
        ),
        (
            "const s = signal(1); const twice = () => s.value * 2;",
            "twice() + 1",
            "s.value",
        ),
        (
            "const s = signal<number[]>([]);",
            "s.value.filter((x) => x > 1).length",
            "s.value",
        ),
        ("const { mark } = props;", "mark.value", "mark.value"),
    ] {
        let (whole, d) = one(module, setup, shown);
        assert_eq!(
            (whole.as_str(), say(&d)),
            ("", format!("[{places}]")),
            "{setup} {shown}"
        );
    }
    // What it is given, by other ways: the same places, or one of every change.
    for (setup, shown) in [
        ("const p = props;", "p.title"),
        ("const p = props; const q = p;", "q.title"),
        ("const box = { p: props };", "box.p.title"),
        ("const all = [props];", "all[0].title"),
        (
            "const p = props.title === \"\" ? { title: \"a\", mark: props.mark } : props;",
            "p.title",
        ),
        ("const get = () => props;", "get().title"),
    ] {
        let (_, d) = one(module, setup, shown);
        let place = d.places.contains("props.title");
        assert!(place || !d.loose.is_empty(), "{setup} {shown}: {}", say(&d));
    }
    // Taken out in the setup, it is the first value for ever.
    let (_, d) = one(module, "const { title } = props;", "title");
    assert_eq!(d, Deps::default());
    // Known not to be known.
    let (_, d) = one(
        module,
        "const by = new Map<string, Signal<number>>();",
        "by.get(\"a\")!.value",
    );
    assert!(!d.unknown.is_empty(), "{}", say(&d));
}

/// What does something can only run again as a whole.
#[test]
fn an_effect_is_seen() {
    for shown in [
        "(() => { props.mark.value = 1; return 1; })()",
        "(() => { console.log(1); return 1; })()",
    ] {
        let (whole, _) = one("", "", shown);
        assert!(!whole.is_empty(), "{shown}");
    }
    // Not the same each time, though nothing is written.
    for shown in [
        "Date.now()",
        "new Date().getTime()",
        "Math.random()",
        "performance.now()",
    ] {
        let (whole, d) = one("", "", shown);
        assert!(
            !whole.is_empty() || !d.loose.is_empty(),
            "{shown}: {}",
            say(&d)
        );
    }
}

/// `props` and `signal` in one object, as the argument of the setup: a place is one whoever made it.
#[test]
fn a_setup_may_be_handed_all_it_needs() {
    let lib = random::LIB
        .replace("export ", "")
        .replace("import type { Element } from \"velt/jsx\";", "");
    for (param, props, make) in [
        ("{ props, signal }", "props", "signal"),
        ("{ props: p, signal: cell }", "p", "cell"),
        ("ctx", "ctx.props", "ctx.signal"),
    ] {
        let src = format!(
            "// @jsxImportSource velt/jsx\nimport type {{ Element }} from \"velt/jsx\";\n{lib}\n\
             type Props = {{ title: string; mark: Signal<number> }};\n\
             type Ctx<P> = {{ props: P; signal: (n: number) => Signal<number> }};\n\
             function made<P>(setup: (ctx: Ctx<P>) => () => Element): (props: P) => Element {{ return (props: P) => setup({{ props, signal: (n: number) => new Signal(n) }})(); }}\n\
             const C = made<Props>(({param}) => {{ const n = {make}(1);\n return () => <p class={{{props}.title}}>{{n.value}}{{{props}.mark.value}}</p>; }});\nfunction main() {{}}\n"
        );
        let l = load_src_at(&repo_root().join("tests/inline/main.velt"), &src);
        let mut p = promises(&[("made", 0, true)], &[("Signal", &["value"])]);
        p.again[0].given = Some("props".to_string());
        let all = repeated(&l, &p);
        let said: Vec<String> = all[0].values.iter().map(|(_, d)| say(d)).collect();
        assert!(all[0].whole.is_empty(), "{param}: {:?}", all[0].whole);
        assert_eq!(
            said,
            [
                "[props.title]",
                "[n.value]",
                "[props.mark, props.mark.value]"
            ],
            "{param}"
        );
    }
}

/// The components of the pages that were measured and of the contract's program, up to where each
/// file starts its page.
#[test]
fn the_pages_of_the_measurements() {
    let from = repo_root().join("poc/ui-ssr");
    let dir = std::env::temp_dir().join(format!("velt-repeats-pages-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("ui")).unwrap();
    for f in std::fs::read_dir(from.join("b/ui/src")).unwrap().flatten() {
        std::fs::copy(f.path(), dir.join("ui").join(f.file_name())).unwrap();
    }
    let types =
        "type Book = { id: number; title: string; author: string; year: number; likes: number };\n\
        type Item = { id: number; title: string; likes: number };\n";
    let mut main = "// @jsxImportSource ./ui\n// (Loads RegExp, for the literals.)\n".to_string();
    for (name, file, end) in [
        ("list", "compiled/browser/b.tsx", "let books:"),
        ("rows", "bench/browser/b.tsx", "window.bench"),
        ("cart", "compiled/contract/ours.tsx", "(globalThis"),
    ] {
        let src = std::fs::read_to_string(from.join(file))
            .unwrap()
            .replace("\r\n", "\n");
        let body: String = (src.split(end).next().unwrap().lines())
            .filter(|l| !l.starts_with("import "))
            .map(|l| {
                format!(
                    "{}\n",
                    l.strip_prefix("const ")
                        .map_or(l.to_string(), |l| format!("export const {l}"))
                )
            })
            .collect();
        let head = "// @jsxImportSource ./ui\nimport { component, signal, type Signal, type Child } from \"./ui/lib\";\n";
        std::fs::write(
            dir.join(format!("{name}.velt")),
            format!("{head}{types}{body}"),
        )
        .unwrap();
        main += &format!("import * as {name} from \"./{name}\";\n");
    }
    main += "function main() {}\n";
    std::fs::write(dir.join("main.velt"), main).unwrap();
    let l = load_file(&dir.join("main.velt"));
    let _ = std::fs::remove_dir_all(&dir);
    let all = repeated(&l, &of_the_app());
    println!("{}", report(&l, &all));
    let values: Vec<&Deps> = all
        .iter()
        .flat_map(|r| r.values.iter().map(|(_, d)| d))
        .collect();
    let known = values
        .iter()
        .filter(|d| d.unknown.is_empty() && d.loose.is_empty())
        .count();
    let whole = all.iter().filter(|r| !r.whole.is_empty()).count();
    println!(
        "{} functions, {whole} whole; {} values, {known} known",
        all.len(),
        values.len()
    );
    assert!(
        whole == 0 && known * 10 >= values.len() * 9,
        "{}",
        report(&l, &all)
    );
    // Written as statements, with nothing left in the program that stands for the whole value.
    let open = all
        .iter()
        .flat_map(|r| &r.values)
        .find(|(s, _)| text(&l, s).contains("\"Close\""));
    assert_eq!(say(&open.expect("the button's text").1), "[open.value]");
}
