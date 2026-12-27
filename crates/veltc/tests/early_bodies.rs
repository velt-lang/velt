//! A body checked while signatures are collected is checked as it is later (#7491). A signature that
//! asks for the result of a function (`ReturnType<typeof f>`) has the body of `f` checked before the
//! passes that follow the collection; a fact one of them fills looks like "there is none" there,
//! and a correct program is refused.
//!
//! So goldens are checked twice: with the result types of their functions left out, and so with
//! each such function's result asked for in a signature too. Where the first is right, so is the
//! second. One golden in [`SAMPLE_ONE_IN`], chosen by a hash of its name; all of them with
//! `VELT_EARLY_BODIES=all`, for a change to the collection or to a pass after it.
//!
//! Only programs that import nothing but std: the changed text is checked in a directory of its own.

mod no_window;
mod test_dir;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// One golden in this many, in the sample.
const SAMPLE_ONE_IN: u64 = 64;

/// Refused with its results asked for, each with what its first message says; one that is right has
/// to leave the list. Not for a fact read too soon (#7491), but for other causes (#7505):
const KNOWN: &[(&str, &str)] = &[
    // What the functions of the program throw is not known yet.
    ("lang/fn_adapter_lent_identity.velt", "mismatched types"),
    (
        "lang/fn_adapter_lent_identity_shared.velt",
        "mismatched types",
    ),
    ("lang/fn_array_nested_throws.velt", "mismatched types"),
    ("lang/iteration_errors_seen.velt", "mismatched types"),
    (
        "lang/module_functions_calling_each_other.velt",
        "mismatched types",
    ),
    ("lang/promise_written_rejects.velt", "mismatched types"),
    (
        "lang/promise_written_rejects_sources.velt",
        "mismatched types",
    ),
    // Nor the type of a constant whose closure is reached on the way.
    (
        "lang/closure_arg_owner_dispatch.velt",
        "type annotation needed for `KK`",
    ),
    (
        "lang/closure_in_closure_shares.velt",
        "type annotation needed for `seen`",
    ),
    (
        "lang/proxy_spread_source_gone.velt",
        "type annotation needed for `mk`",
    ),
    (
        "lang/spread_source_replaced.velt",
        "type annotation needed for `mk`",
    ),
    (
        "lang/simd_fits_pair.velt",
        "module constant `ZERO` depends on itself",
    ),
    // The error of the early body outlives the second check, which has a view for the getter.
    (
        "lang/literal_accessors_conditional.velt",
        "getters and setters in object literals are not supported yet",
    ),
    (
        "lang/rest_fn_type_adapters.velt",
        "where the function type passes its rest arguments",
    ),
    // An overload's implementation has an optional parameter.
    (
        "lang/overload_set_casts_kept.velt",
        "is not supported yet (#936)",
    ),
    // A debug compiler stops (#7504).
    (
        "lang/null_assertion_interface_literal.velt",
        "which an undone check made",
    ),
];

/// Is the golden `name` (its path under `tests/golden`, with `/`) in the sample? By a hash of its
/// name, as eager_std_identity.rs chooses.
fn in_sample(name: &str) -> bool {
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    hash % SAMPLE_ONE_IN == 0
}

/// The top-level function a line begins: its name, its parameters, and the line up to them.
fn function(line: &str) -> Option<(&str, &str, &str)> {
    let head = line.strip_prefix("export ").unwrap_or(line);
    let rest = head.strip_prefix("function ")?;
    let open = rest.find('(')?;
    let name = &rest[..open];
    if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let mut depth = 0;
    let end = open
        + rest[open..].find(|c| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth == 0
        })?;
    let upto = line.len() - rest.len() + end + 1;
    Some((name, &rest[open + 1..end], &line[..upto]))
}

/// `text` with the result types of its top-level functions left out, and those functions' names:
/// the ones whose result `ReturnType` gives (not with a default, an optional or a rest parameter,
/// nor of an overloaded function).
fn without_results(text: &str) -> (String, Vec<String>) {
    let mut names = vec![];
    let mut out = String::new();
    for line in text.lines() {
        let left_out = function(line).and_then(|(name, params, upto)| {
            let result = line[upto.len()..].strip_suffix(" {")?;
            let plain = result.is_empty()
                || result.starts_with(": ")
                    && !["void", "never", " is ", "asserts", "{"]
                        .iter()
                        .any(|w| result.contains(w));
            let once = text.matches(&format!("function {name}(")).count() == 1
                && !text.contains(&format!("function {name}<"));
            let asked = !["?", " = ", "..."].iter().any(|w| params.contains(w));
            (plain && once && asked).then(|| (name.to_string(), format!("{upto} {{")))
        });
        match left_out {
            Some((name, line)) => {
                names.push(name);
                out.push_str(&line);
            }
            None => out.push_str(line),
        }
        out.push('\n');
    }
    (out, names)
}

/// Both forms of the program `text`, when it has a function to ask: they differ in the last lines
/// alone, so what a message says of the program's own lines is the same.
fn forms(text: &str) -> Option<(String, String)> {
    let imports = |l: &&str| l.contains(" from \"") || l.starts_with("import \"");
    let alone = (text.lines().filter(imports)).all(|l| l.contains("\"velt/"));
    if !alone || text.contains("import(") {
        return None;
    }
    let (program, names) = without_results(text);
    if names.is_empty() {
        return None;
    }
    let with = |ty: &dyn Fn(&str) -> String| {
        let asks = names.iter().map(|n| {
            let ty = ty(n);
            format!("function asks_{n}(v: {ty}): void {{}}\n")
        });
        program.clone() + &asks.collect::<String>()
    };
    let plain = with(&|_| "number".to_string());
    Some((plain, with(&|n| format!("ReturnType<typeof {n}>"))))
}

#[test]
fn a_program_is_changed_as_said() {
    let text = "import { f } from \"velt/fs\";\nfunction a(x: number): string {\n  return \"\";\n}\nfunction b(x?: number): string {\n}\nexport function c(g: (n: i64) => void) {\n}\nfunction d(): void {\n}\n";
    let (plain, asked) = forms(text).unwrap();
    assert!(plain.contains("function a(x: number) {\n"), "{plain}");
    assert!(plain.contains("function b(x?: number): string {\n"));
    assert!(asked.ends_with("}\nfunction asks_a(v: ReturnType<typeof a>): void {}\nfunction asks_c(v: ReturnType<typeof c>): void {}\n"), "{asked}");
    assert!(forms("import { f } from \"./_lib\";\nfunction a() {\n}\n").is_none());
    assert!(forms("console.log(1);\n").is_none());
}

fn goldens(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('_') || name == "errors" {
            continue;
        }
        if p.is_dir() {
            goldens(&p, out);
        } else if name.ends_with(".velt") && !p.with_extension("err").exists() {
            out.push(p);
        }
    }
}

/// `velt check` of `text`, written to `file`: whether it is right, and what it reports.
fn check(file: &Path, text: &str, home: &Path) -> (bool, String) {
    std::fs::write(file, text).unwrap();
    let mut velt = no_window::command(env!("CARGO_BIN_EXE_velt"));
    let done = (velt.arg("check").arg(file))
        .env("VELT_HOME", home)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&done.stderr).into_owned();
    (done.status.success(), said)
}

#[test]
fn a_body_asked_for_early_is_checked_as_later() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let every = std::env::var("VELT_EARLY_BODIES").is_ok_and(|v| v == "all");
    let mut files = vec![];
    goldens(&root, &mut files);
    files.sort();
    let programs: Vec<(String, (String, String))> = (files.iter())
        .filter_map(|f| {
            let name = f.strip_prefix(&root).unwrap().to_string_lossy();
            let name = name.replace(std::path::MAIN_SEPARATOR, "/");
            if !(every || in_sample(&name)) {
                return None;
            }
            Some((name, forms(&std::fs::read_to_string(f).ok()?)?))
        })
        .collect();
    let dir = test_dir::TestDir::new();
    let home = dir.path().join("home");
    let (next, right) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let refused = Mutex::new(vec![]);
    let jobs = std::thread::available_parallelism().map_or(1, |n| n.get().min(16));
    std::thread::scope(|scope| {
        for _ in 0..jobs {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some((name, (plain, asked))) = programs.get(i) else {
                    break;
                };
                let own = dir.path().join(format!("p{i}"));
                std::fs::create_dir_all(&own).unwrap();
                let file = own.join("main.velt");
                // Without its result types a program may be wrong (a recursive function needs one).
                if !check(&file, plain, &home).0 {
                    continue;
                }
                right.fetch_add(1, Ordering::Relaxed);
                let (ok, said) = check(&file, asked, &home);
                let known = KNOWN.iter().find(|k| k.0 == name).map(|k| k.1);
                let first = said
                    .lines()
                    .find(|l| l.contains("error: ") || l.contains("ICE: "));
                if ok && known.is_some() {
                    let line = format!("{name}: right now, take it out of `KNOWN`");
                    refused.lock().unwrap().push(line);
                } else if !ok && !known.is_some_and(|k| first.is_some_and(|l| l.contains(k))) {
                    let said: Vec<&str> = said.lines().take(4).collect();
                    let said = said.join("\n  ");
                    refused.lock().unwrap().push(format!("{name}:\n  {said}"));
                }
            });
        }
    });
    let (right, refused) = (right.into_inner(), refused.into_inner().unwrap());
    eprintln!(
        "{right} of {} programs are right without result types",
        programs.len()
    );
    assert!(
        refused.is_empty(),
        "refused only where a signature asks for the results of their functions ({}):\n{}",
        refused.len(),
        refused.join("\n")
    );
    let least = if every { 2_000 } else { 20 };
    assert!(right >= least, "only {right} programs were compared");
}
