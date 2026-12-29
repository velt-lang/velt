//! The editor's check and `velt check` report the same errors: both start with the same rewrites
//! of the source (`velt_sema`'s `source_rewrites`).

mod common;

use common::programs::load_src;
use velt_common::Diagnostic;
use velt_sema::ide::check_for_ide;

/// The errors of `src` as `velt check` and as the editor reports them.
fn errors(src: &str) -> [Vec<String>; 2] {
    let l = load_src(src);
    let shown = |ds: &[Diagnostic]| {
        let mut out: Vec<String> = (ds.iter().filter(|d| d.is_error()))
            .map(|d| d.render(&l.sm))
            .collect();
        out.sort();
        out.dedup();
        out
    };
    let checked = l.check().1;
    [
        shown(&checked),
        shown(check_for_ide(&l.modules, l.root, None).diagnostics()),
    ]
}

/// One program per rewrite, each with nothing wrong: an editor that leaves the rewrite out shows
/// an error, or used to.
#[test]
fn a_program_without_errors_has_none_in_the_editor() {
    let programs = [
        // Interfaces declared in parts, one of them in a namespace, as JSX providers do.
        "interface Box { w: number; }\ninterface Box { h: number; }\nnamespace UI { export interface Tags { a: Box; } export interface Tags { b: Box; } }\nfunction area(b: Box, t: UI.Tags): number { return b.w * b.h + t.a.w + t.b.h; }\nfunction main() { const b = { w: 2, h: 3 }; console.log(area(b, { a: b, b })); }\n",
        // An alias that names itself.
        "type Tree = { kids: Tree[]; v: number };\nfunction sum(t: Tree): number { let s = t.v; for (const k of t.kids) { s += sum(k); } return s; }\nfunction main() { console.log(sum({ v: 1, kids: [{ v: 2, kids: [] }] })); }\n",
        // An interface that is called.
        "interface Fmt { (n: number): string; }\nconst f: Fmt = (n) => `<${n}>`;\nfunction main() { console.log(f(3)); }\n",
        // A pattern at the top of a module.
        "const { a, b: [c] } = { a: 1, b: [2] };\nfunction main() { console.log(a + c); }\n",
        // An assertion as the target of an assignment.
        "class C { x: number | null = 1; }\nfunction main() { const c = new C(); c.x! += 1; c.x!++; console.log(c.x); }\n",
        // A closure that assigns its parameter, which another closure holds.
        "function main() { const f = (n: number) => { const g = () => n; n = n + 1; return g() + n; }; console.log(f(1)); }\n",
        // A property the program gives `globalThis`.
        "function main() { (globalThis as { count?: number }).count = 2; console.log((globalThis as { count?: number }).count); }\n",
    ];
    let mut wrong = vec![];
    for (i, src) in programs.iter().enumerate() {
        let [check, editor] = errors(src);
        if !check.is_empty() || !editor.is_empty() {
            wrong.push(format!(
                "program {i}: check {check:#?}, editor {editor:#?}\n"
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.concat());
}

/// And what is wrong is reported in the same words at the same places.
#[test]
fn the_editor_reports_the_errors_of_the_check() {
    let programs = [
        "interface Box { w: number; }\ninterface Box { w: string; }\nfunction main() { const b: Box = { w: 1 }; console.log(b.w); }\n",
        "type Tree = { kids: Tree[]; v: number };\nfunction main() { const t: Tree = { v: \"x\", kids: [] }; console.log(t.v); }\n",
        "const f = (n: number) => { const g = () => n; n = \"a\"; return g(); };\nfunction main() { console.log(f(1)); }\n",
    ];
    for src in programs {
        let [check, editor] = errors(src);
        assert!(!check.is_empty(), "no error: {src}");
        assert_eq!(check, editor, "{src}");
    }
}

/// The editor's check says when `velt check` would ask a generator: then alone it has to be asked for
/// more. Also beside an error, where the generators still run.
#[test]
fn the_editor_knows_whether_a_generator_is_asked() {
    let of = |code: &str| {
        format!("declare generated(\"./gen\") function describe<T>(): string;\n{code}")
    };
    let calls = of("function main() { console.log(describe<{ a: number }>()); }\n");
    let through = of("function tell<T>(): string { return describe<T>(); }\nfunction main() { console.log(tell<{ a: number }>()); }\n");
    let never = of("function tell<T>(): string { return describe<T>(); }\nfunction main() { console.log(1); }\n");
    let plain = "function main() { console.log([1, 2].map((n) => n + 1).length); }\n";
    for (src, asked) in [
        (calls.as_str(), true),
        (&through, true),
        (&never, false),
        (plain, false),
    ] {
        let l = load_src(src);
        let editor = check_for_ide(&l.modules, l.root, None);
        assert_eq!(!editor.asked_generators().is_empty(), asked, "{src}");
        let refused = l.check().1;
        let by_check = (refused.iter()).any(|d| d.message.contains("is a generated function"));
        assert_eq!(by_check, asked, "{src}");
    }
    let wrong = format!("{calls}const n: number = \"one\";\n");
    let l = load_src(&wrong);
    let editor = check_for_ide(&l.modules, l.root, None);
    assert!(!editor.asked_generators().is_empty());
}
