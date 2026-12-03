//! `globalThis.<name>` of each of Node's globals where a local of that name hides it (#1605):
//! each read either works as it does without the local, or is the error saying it isn't
//! supported yet. No message shows the rewrite's internal name.

mod common;

use std::collections::BTreeMap;

use common::programs::load_src;

/// The ways a global is read, one per line: a value, a call, `typeof`, a member.
const FORMS: [&str; 4] = [
    "const v = globalThis.G; return 0;",
    "globalThis.G(); return 0;",
    "const t = typeof globalThis.G; return t.length;",
    "const m = globalThis.G.name; return 0;",
];

/// Static members of the globals that have them, read through `globalThis` (`Symbol.iterator`,
/// `Number.MAX_SAFE_INTEGER`): the global's companion class, not its call signature.
const STATICS: [(&str, &str); 15] = [
    ("Symbol", "iterator"),
    ("Symbol", "asyncIterator"),
    ("Symbol", "toPrimitive"),
    ("Symbol", "for(\"k\")"),
    ("Number", "MAX_SAFE_INTEGER"),
    ("Number", "EPSILON"),
    ("Number", "isInteger(1)"),
    ("Number", "parseFloat(\"1\")"),
    ("String", "fromCharCode(65)"),
    ("Math", "PI"),
    ("Object", "keys({ a: 1 })"),
    ("JSON", "stringify(1)"),
    ("Date", "now()"),
    ("Array", "isArray([])"),
    ("Promise", "resolve(1)"),
];

/// The program: a function per global and form, whose parameter is named after the global
/// (`hide`) or not.
fn program(hide: bool) -> String {
    let mut s = String::new();
    for (g, name) in velt_sema::node_global_names().enumerate() {
        if name == "globalThis" {
            continue;
        }
        let param = if hide { name } else { "unused" };
        let statics = (STATICS.iter())
            .filter(|(of, _)| *of == name)
            .map(|(_, m)| format!("const s = globalThis.{name}.{m}; return 0;"));
        let forms = FORMS.iter().map(|f| f.replace('G', name)).chain(statics);
        for (k, body) in forms.enumerate() {
            s.push_str(&format!(
                "function f{g}_{k}({param}: number): number {{ {body} }}\n"
            ));
        }
    }
    s
}

/// The error messages of `src`, by line.
fn errors(src: &str) -> BTreeMap<usize, Vec<String>> {
    let l = load_src(src);
    let (_, d) = l.check();
    let mut out: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for r in l.render(&d).lines() {
        // `file:line:col: error: message`
        let mut parts = r.splitn(4, ':');
        let (_, line, _, rest) = (parts.next(), parts.next(), parts.next(), parts.next());
        let (Some(line), Some(rest)) = (line.and_then(|l| l.parse().ok()), rest) else {
            continue;
        };
        if let Some(msg) = rest.trim().strip_prefix("error: ") {
            out.entry(line).or_default().push(msg.to_string());
        }
    }
    out
}

#[test]
fn a_hidden_global_reads_the_global_or_is_not_supported_yet() {
    let base = errors(&program(false));
    let hidden = errors(&program(true));
    let lines: Vec<String> = program(true).lines().map(str::to_string).collect();
    let mut wrong = vec![];
    for (line, msgs) in &hidden {
        let src = lines.get(line - 1).cloned().unwrap_or_default();
        for m in msgs {
            let leaks = m.contains("globalThis:");
            let unsupported = m.contains("where a local named") && m.contains("not supported yet");
            // A read that fails without the local too may fail the same way with it.
            let as_without = base.get(line).is_some_and(|b| b.contains(m));
            if leaks || !(unsupported || as_without) {
                wrong.push(format!("{src}\n    {m}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
