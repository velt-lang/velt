//! What a save changed that a value may be made of, by the source: which of the module-level values the
//! running program holds are made again (velt_codegen_cl `dev/refresh.rs`).
//!
//! A value is made again when what the user wrote of it changed: its initializer, or a constant, a
//! type or a class's fields that the initializer names, itself or in a function it ran. A compiled
//! function differs for other reasons too (more of std is loaded, or the compiler knows more of its
//! callers), and a value made anew for these would be the program's state thrown away by a save
//! that has nothing to do with it.
//!
//! By name, in the text, like [`super::users`]: one that has another meaning of an edited name is
//! among them for nothing, which matters only if its code differs as well. A function is not
//! followed further: that a value was made with it the program notes itself, and what an edited one
//! made before stays (docs/internals/design/hot-reload.md, decision 2).

use super::users::words;
use super::{Def, File, Snapshot};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The name of what stands for a module's top-level statements.
const STATEMENTS: &str = "<";
/// What a module's default export is called in its text.
const DEFAULT: &str = "default";

/// The top-level names (`GAP`, `Theme`), functions and methods (`User.greet`) of the program that
/// changed from `old` to `new`, or name what did, functions only edited left out. `None`: a file
/// changed whose users the text doesn't say.
pub fn touched(old: &Snapshot, new: &Snapshot) -> Option<Vec<String>> {
    // One that comes or goes is told by the import that names it.
    let was: HashMap<&Path, u64> = old.others.iter().map(|(p, h)| (&**p, *h)).collect();
    let differs = |(p, h): &(PathBuf, u64)| was.get(&**p).is_some_and(|was| was != h);
    if new.others.iter().any(differs) {
        return None;
    }
    let mut names = HashSet::new();
    let none = File::default();
    for (path, now) in new.files.iter().filter(|(p, f)| !old.shares(p, f)) {
        let was = old.files.get(path).map_or(&none, |f| &**f);
        differing(path, was, now, &mut names)?;
    }
    for (path, was) in &old.files {
        if !new.files.contains_key(path) {
            differing(path, was, &none, &mut names)?;
        }
    }
    let mut own = edited_literals(old, new);
    if names.is_empty() {
        return Some(own);
    }
    // The texts a JSX runtime puts between expressions are read by their names alone.
    if names.iter().any(|n| n.starts_with("jsx")) {
        return None;
    }
    let all = with_users(new, names);
    let mut whole = new.files.values().filter(|f| f.whole);
    if whole.any(|f| words(&f.rest).any(|(_, w)| all.iter().any(|n| n == w))) {
        return None;
    }
    own.extend(all);
    own.sort();
    own.dedup();
    Some(own)
}

/// The constants and static fields with a function literal that was edited: one that ran while the
/// value was made is a part of its initializer. Nobody else has a copy of it.
fn edited_literals(old: &Snapshot, new: &Snapshot) -> Vec<String> {
    let mut out = vec![];
    for (path, now) in new.files.iter().filter(|(p, f)| !old.shares(p, f)) {
        let was = old.files.get(path).into_iter().flat_map(|f| &f.defs);
        let was: HashSet<(&str, &str)> = (was.flat_map(|d| &d.bodies))
            .map(|b| (&*b.name, &*b.text))
            .collect();
        let values = now
            .defs
            .iter()
            .flat_map(|d| &d.bodies)
            .filter(|b| b.of_value);
        let edited = values.filter(|b| !was.contains(&(&*b.name, &*b.text)));
        out.extend(edited.map(|b| plain(&b.name).to_string()));
    }
    out
}

/// Adds to `names` the constants, types and classes that differ between `was` and `now`.
fn differing(path: &Path, was: &File, now: &File, names: &mut HashSet<String>) -> Option<()> {
    if was.src == now.src {
        return Some(());
    }
    // A text that is no module: what a program imports of it (JSON, a style) it calls as it likes.
    path.to_str()
        .and_then(vpm::sources::strip_source_extension)?;
    if was.whole || now.whole {
        return None;
    }
    if was.script != now.script {
        names.insert(STATEMENTS.into());
    }
    names.extend(only_in_one(imported(was), imported(now)));
    for def in was.defs.iter().filter(|d| !has(now, d)) {
        names.extend(declared(def));
    }
    for def in now.defs.iter().filter(|d| !has(was, d)) {
        names.extend(declared(def));
    }
    Some(())
}

/// Has `file` this definition, but for the bodies of functions? Of a function: is it as it was but for its
/// body, or not in both? A default (`gap = 18`) is in the code of whoever calls it without one.
fn has(file: &File, def: &Def) -> bool {
    if def.is_function {
        let mut same = file.defs.iter().filter(|d| d.name == def.name);
        return same.all(|d| d.shape == def.shape);
    }
    def.import || file.defs.iter().any(|d| d.outline == def.outline)
}

/// What an import or a list of exports says of each name (`GAP as Space` of `./sizes`), with the name
/// itself.
fn imported(file: &File) -> HashSet<(String, String)> {
    let mut out = HashSet::new();
    for def in file.defs.iter().filter(|d| d.import) {
        let quoted = def.outline.rfind(['"', '\'']).and_then(|hi| {
            let lo = def.outline[..hi].rfind(['"', '\''])?;
            Some((&def.outline[..lo], &def.outline[lo..hi]))
        });
        let (names, from) = quoted.unwrap_or((&def.outline, ""));
        for part in names.split([',', '{', '}', ';']) {
            let name = words(part).map(|(_, w)| w).filter(|w| !is_keyword(w));
            if let Some(name) = name.last() {
                out.insert((name.to_string(), format!("{} {from}", part.trim())));
            }
        }
    }
    out
}

fn only_in_one(a: HashSet<(String, String)>, b: HashSet<(String, String)>) -> Vec<String> {
    let names = a.symmetric_difference(&b);
    names.map(|(name, _)| name.clone()).collect()
}

/// The words before a declaration's name, and in a list of imports.
fn is_keyword(word: &str) -> bool {
    [
        "export",
        "declare",
        "const",
        "let",
        "var",
        "enum",
        "type",
        "interface",
        "namespace",
        "abstract",
        "class",
        "struct",
        "import",
        "from",
        "as",
    ]
    .contains(&word)
}

/// The names `def` declares: for a pattern, every word of it, and what the values it takes apart are kept as
/// (`<destructured …>`), which is called as the statements are.
fn declared(def: &Def) -> Vec<String> {
    let name = head(&def.name);
    if !name.starts_with('#') {
        return vec![name.to_string()];
    }
    // (`{ a, b } = o` of `const n = 1, { a, b } = o;`.)
    let is_pattern = def.outline.contains("const ")
        || def.outline.contains("let ")
        || def.outline.trim_start().starts_with(['{', '[']);
    let pattern = def.outline.split('=').next().unwrap_or(&def.outline);
    let names = words(pattern).filter(|(_, w)| !is_keyword(w));
    let names = names.map(|(_, w)| w.to_string());
    match is_pattern {
        true => names.chain([STATEMENTS.to_string()]).collect(),
        false => names.take(1).collect(),
    }
}

/// `App` of `const App`, `User` of `User.greet`.
fn head(name: &str) -> &str {
    let name = plain(name);
    name.split('.').next().unwrap_or(name)
}

fn plain(name: &str) -> &str {
    name.strip_prefix("const ").unwrap_or(name)
}

/// `names` with those of the constants, types and classes of `new` that name one of them, in turn, and of
/// the functions whose parameters do, and the functions that name one of all these.
fn with_users(new: &Snapshot, mut names: HashSet<String>) -> Vec<String> {
    let named = |text: &str, names: &HashSet<String>| words(text).any(|(_, w)| names.contains(w));
    // Who names each word: a definition, or (`None`) the statements of a module. A body that names one has only
    // itself to do with it; what a function's parameters name, as a default, is in the code of its callers too.
    let mut by_word: HashMap<&str, Vec<Option<&Def>>> = HashMap::new();
    for file in new.files.values() {
        for text in &file.script {
            note(&mut by_word, text, None);
        }
        for def in &file.defs {
            let text = match def.is_function {
                true => &def.shape,
                false => &def.outline,
            };
            note(&mut by_word, text, Some(def));
            if def.import && default_of(&def.outline).is_some() {
                by_word.entry(DEFAULT).or_default().push(Some(def));
            }
        }
    }
    let mut todo: Vec<String> = names.iter().cloned().collect();
    while let Some(name) = todo.pop() {
        for of in by_word.get(&*name).into_iter().flatten() {
            let more = match of {
                None => vec![STATEMENTS.to_string()],
                Some(def) if def.import => renamed(&def.outline, &name),
                Some(def) => declared(def),
            };
            for name in more {
                if names.insert(name.clone()) {
                    todo.push(name);
                }
            }
        }
    }
    let mut out = vec![];
    for def in new.files.values().flat_map(|f| &f.defs) {
        let whole = def.is_function && named(&def.shape, &names);
        for body in def
            .bodies
            .iter()
            .filter(|b| whole || named(&b.text, &names))
        {
            out.push(plain(&body.name).to_string());
        }
    }
    out.extend(names);
    out
}

/// Notes `of` for each word of `text`, once.
fn note<'a>(
    by_word: &mut HashMap<&'a str, Vec<Option<&'a Def>>>,
    text: &'a str,
    of: Option<&'a Def>,
) {
    for (_, word) in words(text) {
        let all = by_word.entry(word).or_default();
        let last = all.last().map(|last| last.map(std::ptr::from_ref));
        if last != Some(of.map(std::ptr::from_ref)) {
            all.push(of);
        }
    }
}

/// What an import or a list of exports calls `name` besides.
fn renamed(shape: &str, name: &str) -> Vec<String> {
    let words: Vec<&str> = words(shape).map(|(_, w)| w).collect();
    let as_another = words.windows(3).filter(|w| w[1] == "as" && w[0] == name);
    let default = default_of(shape).filter(|_| name == DEFAULT);
    let names = as_another.map(|w| w[2]).chain(default);
    names.map(String::from).collect()
}

/// What an import calls the default export of its module (`Size` of `import Size from "./size"`).
fn default_of(shape: &str) -> Option<&str> {
    let names = shape.strip_prefix("import ")?.trim_start();
    let (_, first) = words(names).next().filter(|(at, _)| *at == 0)?;
    (!is_keyword(first)).then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(old: &[(&str, &str)], new: &[(&str, &str)]) -> Option<Vec<String>> {
        let shot =
            |files: &[(&str, &str)]| Snapshot::of(files.iter().map(|(p, s)| (Path::new(p), *s)));
        touched(&shot(old), &shot(new))
    }

    const MAIN: &str = "import { signal } from \"velt/x\";
import { GAP as Space } from \"./sizes\";
const WIDE = Space * 2;
const Theme = { gap: WIDE };
class Box { n = WIDE; add(): void { this.n += 1; } }
enum Kind { A = 1 }
type Size = { wide: number };
const list = [1].map((x) => x + 1);
function wide(): number { return WIDE; }
function names(b: Box): number { return b.n; }
function other(k: Kind): number { return 5; }
";
    const SIZES: &str =
        "export const GAP = 18;\nexport const LOW = 3;\nfunction low() { return LOW; }\n";

    fn main_with(from: &str, to: &str) -> Vec<String> {
        assert!(MAIN.contains(from), "{from}");
        let now = MAIN.replace(from, to);
        of(
            &[("main.velt", MAIN), ("sizes.velt", SIZES)],
            &[("main.velt", &now), ("sizes.velt", SIZES)],
        )
        .unwrap()
    }

    #[test]
    fn functions_comments_and_more_of_std_touch_nothing() {
        for (from, to) in [
            ("return 5", "return [5].length"),
            ("this.n += 1", "this.n += 2"),
            ("enum", "// more\nenum"),
            ("{ signal }", "{ signal, computed }"),
            (
                "function other",
                "function more() { return WIDE; }\nfunction other",
            ),
        ] {
            let found = main_with(from, to);
            assert!(found.iter().all(|n| n == "computed"), "{from}: {found:?}");
        }
    }

    #[test]
    fn a_constant_touches_all_that_names_it_and_what_is_made_of_it() {
        let now = SIZES.replace("18", "20");
        let all = of(
            &[("main.velt", MAIN), ("sizes.velt", SIZES)],
            &[("main.velt", MAIN), ("sizes.velt", &now)],
        )
        .unwrap();
        for name in ["GAP", "Space", "WIDE", "Theme", "Box", "wide", "names"] {
            assert!(all.iter().any(|n| n == name), "{name}: {all:?}");
        }
        for name in ["LOW", "low", "list", "Kind", "other", "Size"] {
            assert!(!all.iter().any(|n| n == name), "{name}: {all:?}");
        }
    }

    #[test]
    fn types_fields_and_literals_that_ran_are_edits() {
        let has = |from: &str, to: &str, name: &str| main_with(from, to).iter().any(|n| n == name);
        assert!(has("A = 1", "A = 2", "other"));
        assert!(has("n = WIDE", "n = 4", "names"));
        assert!(has("x + 1", "x + 2", "list"));
        assert!(!has("x + 1", "x + 2", "Theme"));
        assert!(has("{ GAP as Space }", "{ LOW as Space }", "wide"));
    }

    /// `rep()` has the default of `n` in its own code, not in `rep`'s.
    #[test]
    fn a_default_is_of_whoever_calls() {
        let main = "const GAP = 1;
function rep(n = GAP): number[] { return [n]; }
function via(): number[] { return rep(); }
function own(a = 3): number { return a; }
const first = rep();
const second = via();
const third = own();
";
        let found = |from: &str, to: &str| {
            let now = main.replace(from, to);
            of(&[("main.velt", main)], &[("main.velt", &now)]).unwrap()
        };
        let has =
            |found: &[String], names: &[&str]| names.iter().all(|n| found.iter().any(|f| f == n));
        let gap = found("GAP = 1", "GAP = 5");
        assert!(
            has(&gap, &["rep", "via", "first"]) && !has(&gap, &["third"]),
            "{gap:?}"
        );
        let own = found("a = 3", "a = 4");
        assert!(
            has(&own, &["own", "third"]) && !has(&own, &["first"]),
            "{own:?}"
        );
    }

    #[test]
    fn a_module_that_comes_or_goes_touches_what_it_declares() {
        let two = [("main.velt", MAIN), ("sizes.velt", SIZES)];
        let gone = of(&two, &two[..1]).unwrap();
        assert!(gone.iter().any(|n| n == "wide") && !gone.iter().any(|n| n == "other"));
        let more = [two[0], two[1], ("new.velt", "export const NEW = 1;")];
        assert_eq!(of(&two, &more).unwrap(), ["NEW"]);
        // A package's file that comes says nothing, one that changed isn't followed.
        let with = |hash: u64| Snapshot {
            others: vec![("p/index.velt".into(), hash)],
            ..Snapshot::of([(Path::new("main.velt"), MAIN)])
        };
        let none = Snapshot::of([(Path::new("main.velt"), MAIN)]);
        assert_eq!(touched(&none, &with(1)), Some(vec![]));
        assert_eq!(touched(&with(2), &with(1)), None);
        // What names a file that is no module isn't in the text.
        assert_eq!(of(&two, &[two[0], two[1], ("a.json", "{}")]), None);
    }

    #[test]
    fn a_default_export_and_the_statements_of_a_module_are_followed() {
        let main = "import Size from \"./size\";\nfunction f() { return Size; }\nconst K = 1;\nconsole.log(K);\n";
        let size = |n: u32| format!("export default {n};\n");
        let found = of(
            &[("main.velt", main), ("size.velt", &size(1))],
            &[("main.velt", main), ("size.velt", &size(2))],
        );
        assert!(found.unwrap().iter().any(|n| n == "f"));
        let from = main.replace("./size", "./other");
        let found = of(&[("main.velt", main)], &[("main.velt", &from)]).unwrap();
        assert!(found.iter().any(|n| n == "f"), "{found:?}");
        let now = main.replace("K = 1", "K = 2");
        assert!(of(&[("main.velt", main)], &[("main.velt", &now)])
            .unwrap()
            .contains(&"<".to_string()));
    }

    /// What a save of a constant pays in a program of 500 files and 30,000 functions, one of a function's body,
    /// and one of a constant that the next of 40 is made of, and so on.
    /// `cargo test --release -p veltc --lib -- --ignored --nocapture touched_at_size`
    #[test]
    #[ignore = "a measurement"]
    fn touched_at_size() {
        let body =
            "  let sum = 0;\n  for (const part of parts) { sum += part.length * scale(part); }\n  \
                    return sum === 0 ? fallback : `${sum} of ${parts.length}`;\n";
        let file = |f: usize, gap: u32, sum: &str| {
            let mut out =
                format!("import {{ GAP{f} as Space }} from \"./sizes\";\nconst GAP = {gap};\n");
            for c in 0..40 {
                let of = if c == 0 {
                    "GAP".to_string()
                } else {
                    format!("C{f}x{}", c - 1)
                };
                out += &format!("const C{f}x{c} = {of} + {c};\n");
            }
            for n in 0..60 {
                let body = if n == 0 {
                    body.replace("sum = 0", sum)
                } else {
                    body.to_string()
                };
                out += &format!("export function f{f}x{n}(parts: string[]): string {{\n{body}}}\n");
            }
            out
        };
        let files = |gap: u32, sum: &str| -> Vec<(String, String)> {
            (0..500)
                .map(|f| match f {
                    0 => ("f0.velt".into(), file(0, gap, sum)),
                    _ => (format!("f{f}.velt"), file(f, 1, "sum = 0")),
                })
                .collect()
        };
        let shot = |files: &[(String, String)]| {
            Snapshot::of(
                files
                    .iter()
                    .map(|(p, s)| (Path::new(p.as_str()), s.as_str())),
            )
        };
        let first = files(1, "sum = 0");
        let old = shot(&first);
        let next = |gap: u32, sum: &str| {
            let mut new = old.clone();
            new.replace(Path::new("f0.velt"), &file(0, gap, sum))
                .unwrap();
            new
        };
        let size: usize = first.iter().map(|(_, s)| s.len()).sum();
        for (what, new) in [
            ("a body", next(1, "sum = 1")),
            ("a constant", next(2, "sum = 0")),
        ] {
            let start = std::time::Instant::now();
            let found = touched(&old, &new).unwrap().len();
            println!(
                "{what}: {:?} for {size} bytes, {found} names",
                start.elapsed()
            );
        }
    }
}
