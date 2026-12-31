//! Every name some goldens declare, renamed in the editor to a new name and to one the file has already:
//! a rename that is given leaves the program without an error and with the same output, whatever it is
//! that is renamed, and a new name is never refused without a reason that is written here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

use serde_json::{json, Value};
use velt_common::FileId;
use velt_syntax::{ast, visit};

mod lsp_support;

use lsp_support::{applied, position, url, Server};

/// Which of all programs are gone through ([`is_of`]): `VELT_RENAME_PROGRAMS=3/12` asks for another part,
/// `0/1` for all, which takes an hour or more, and `a.velt,b.velt` for these programs.
const PART: (u64, u64) = (0, 300);

/// Gone through whatever the part: what once was refused in them.
const ALWAYS: [&str; 2] = ["array_callback_index.velt", "index_signatures.velt"];

/// Whether the golden `name` is of part `part`, counted from 0, of `parts`. Its name alone says so: another
/// golden moves none of the others in or out.
fn is_of(name: &str, (part, parts): (u64, u64)) -> bool {
    // FNV-1a, whose low bits say little of a name's first letters.
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    (hash >> 16) % parts == part
}

/// A name no golden has.
const FRESH: &str = "zebra9";

/// The same for a class of errors: how an error is printed depends on whether its class's name ends so, in Node
/// too (`Error: no` or `zebra9 [Error]: no`).
const FRESH_ERROR: &str = "Zebra9Error";

/// The small goldens of the language that are one file, need nothing and end well.
fn programs() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/lang");
    let mut all: Vec<PathBuf> = (std::fs::read_dir(&dir).expect("the goldens"))
        .map(|e| e.expect("a golden").path())
        .filter(|p| p.extension().is_some_and(|e| e == "velt"))
        .filter(|p| {
            let has = |ext: &str| p.with_extension(ext).exists();
            has("out") && !has("code") && !has("stderr") && !has("err")
        })
        .filter(|p| {
            let text = std::fs::read_to_string(p).expect("a golden");
            (400..1600).contains(&text.len())
                && !["requires", "\"./", "\"../", "// check", "@jsxImportSource"]
                    .iter()
                    .any(|w| text.contains(w))
        })
        .collect();
    all.sort();
    let asked = std::env::var("VELT_RENAME_PROGRAMS").ok();
    if let Some(named) = asked.as_ref().filter(|a| a.ends_with(".velt")) {
        let named: Vec<&str> = named.split(',').collect();
        all.retain(|p| named.contains(&&*p.file_name().unwrap_or_default().to_string_lossy()));
        assert_eq!(all.len(), named.len(), "of {named:?} there are {all:?}");
        return all;
    }
    let part = asked.map(|asked| {
        let numbers = asked.split_once('/').map(|(k, n)| (k.parse(), n.parse()));
        match numbers {
            Some((Ok(k), Ok(n))) if k < n => (k, n),
            _ => panic!("VELT_RENAME_PROGRAMS={asked}: neither a part, as 0/300 or 3/12, nor programs, as a.velt,b.velt"),
        }
    });
    all.retain(|p| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        is_of(&name, part.unwrap_or(PART)) || part.is_none() && ALWAYS.contains(&&*name)
    });
    all
}

/// Only declarations: a search for angle brackets would also try to rename type arguments.
#[derive(Default)]
struct TypeParameters {
    places: BTreeSet<usize>,
    overloads: BTreeMap<usize, String>,
}

impl TypeParameters {
    fn add(&mut self, params: &[ast::GenericParam]) {
        self.places
            .extend(params.iter().map(|p| p.name.span.lo as usize));
    }

    fn methods(&mut self, params: &[ast::GenericParam], methods: &[ast::Method]) {
        self.add(params);
        for m in methods {
            self.overloads(&m.decl);
        }
    }

    // The usual walk takes only the signature with a body.
    fn overloads(&mut self, f: &ast::FnDecl) {
        for sig in &f.overloads {
            self.add(&sig.generics);
            for p in &sig.generics {
                self.overloads
                    .insert(p.name.span.lo as usize, sig.name.name.clone());
            }
            visit::walk_sig_types(sig, self);
        }
    }
}

impl<'a> visit::Visit<'a> for TypeParameters {
    fn item(&mut self, item: &'a ast::Item) {
        use ast::ItemKind as I;
        match &item.kind {
            I::Function(f) => self.overloads(f),
            I::Class(t) | I::Struct(t) => self.methods(&t.generics, &t.methods),
            I::Extend(t) => self.methods(&t.generics, &t.methods),
            I::Interface(t) => {
                self.add(&t.generics);
                for m in &t.methods {
                    self.add(&m.sig.generics);
                }
                for c in &t.call_sigs {
                    self.add(&c.sig.generics);
                }
            }
            I::TypeAlias(a) => self.add(&a.generics),
            I::ExternFn(sig) => self.add(&sig.generics),
            _ => {}
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, _: &'a ast::Block) {
        self.add(&sig.generics);
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        visit::walk_pattern(&v.pattern, self);
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        if let ast::ExprKind::Arrow {
            type_params,
            params,
            ..
        } = &e.kind
        {
            self.add(type_params);
            for d in params.iter().filter_map(|p| p.default.as_ref()) {
                visit::walk_expr(d, self);
            }
        }
    }

    fn ty(&mut self, t: &'a ast::TypeExpr) {
        match &t.kind {
            ast::TypeExprKind::GenericFunction { type_params, .. } => self.add(type_params),
            ast::TypeExprKind::Callable { sigs, .. } => {
                for s in sigs {
                    self.add(&s.sig.generics);
                }
            }
            _ => {}
        }
    }
}

struct Names {
    declared: Vec<(usize, String)>,
    parameters: Vec<(usize, String)>,
    overloads: BTreeMap<usize, String>,
    words: Vec<String>,
}

/// Where a name is declared in `text`, and every word in it that may be one.
fn names(text: &str) -> Names {
    let (module, _) = velt_syntax::parse_file(FileId(0), text);
    let mut parameters = TypeParameters::default();
    visit::walk_module(&module, &mut parameters);
    let (uses, _) = velt_syntax::scope::uses(&module);
    // A name of std's is given no other.
    let of_std: BTreeSet<usize> = (module.items.iter())
        .filter_map(|i| match &i.kind {
            velt_syntax::ast::ItemKind::Import(i) if i.from.starts_with("velt/") => Some(&i.names),
            _ => None,
        })
        .flat_map(|names| names.iter().filter(|n| n.alias.is_none()))
        .map(|n| n.name.span.lo as usize)
        .collect();
    let mut declared: BTreeSet<usize> = (uses.iter())
        .filter_map(|(_, d)| Some(d.as_ref()?.span.lo as usize))
        .filter(|at| !of_std.contains(at))
        .collect();
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    // Words in comments and strings declare nothing.
    let comments = |at: usize| {
        let line = &text[text[..at].rfind('\n').map_or(0, |i| i + 1)..at];
        let in_string = |quote: char| line.matches(quote).count() % 2 == 1;
        line.contains("//")
            || line.trim_start().starts_with(['*', '/'])
            || ['"', '`'].into_iter().any(in_string)
    };
    let mut words = vec![];
    let mut before = "";
    let mut before_ends = 0;
    let mut at = 0;
    for word in text.split(|c: char| !is_word(c)) {
        let lo = at;
        at += word.len()
            + text[at + word.len()..]
                .chars()
                .next()
                .map_or(0, char::len_utf8);
        if word.is_empty() {
            continue;
        }
        let commented = comments(lo);
        // What nothing uses, and types, which are no values. `_` declares nothing, and `<const T>` a type
        // parameter, already counted by the walk.
        let follows = text[before_ends..lo].trim().is_empty()
            && !text[..before_ends - before.len()]
                .trim_end()
                .ends_with(['<', ',']);
        if follows
            // (`const enum E`, `class extends B`.)
            && !["_", "enum", "extends", "implements"].contains(&word)
            && [
                "let",
                "const",
                "function",
                "class",
                "type",
                "interface",
                "enum",
            ]
            .contains(&before)
            && !commented
        {
            declared.insert(lo);
        }
        (before, before_ends) = (if commented { "" } else { word }, lo + word.len());
        if word.starts_with(|c: char| !c.is_ascii_digit()) {
            words.push(word.to_string());
        }
    }
    let name = |lo: usize| {
        let end = text[lo..].find(|c| !is_word(c)).unwrap_or(text.len() - lo);
        (lo, text[lo..lo + end].to_string())
    };
    let declared = declared
        .difference(&parameters.places)
        .copied()
        .map(name)
        .filter(|n| !n.1.is_empty())
        .collect();
    words.sort();
    words.dedup();
    let overloads = parameters.overloads;
    let parameters = parameters.places.into_iter().map(name).collect();
    Names {
        declared,
        parameters,
        overloads,
        words,
    }
}

/// What `text` prints, run in `dir`, or what is said of it.
fn output(dir: &Path, text: &str) -> Result<String, String> {
    std::fs::write(dir.join("main.velt"), text).expect("main");
    let out = Command::new(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "main.velt"])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .output()
        .expect("run velt");
    match out.status.success() {
        true => Ok(String::from_utf8_lossy(&out.stdout).to_string()),
        false => Err(String::from_utf8_lossy(&out.stderr).to_string()),
    }
}

/// The words of `text` with both names as one: a class prints its name, and an error too, `an U` as `a
/// zebra9`. Blanks count as one, line breaks too: how long a name is decides where a printed object is broken
/// into lines.
fn unnamed(text: &str, names: [&str; 2]) -> String {
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let mut out = String::new();
    // Where the article before the next word begins.
    let mut article = None;
    for part in text.split_inclusive(|c| !is_word(c)) {
        let word = part.trim_end_matches(|c| !is_word(c));
        let named = names.contains(&word);
        if let Some(at) = article.filter(|_| named) {
            out.replace_range(at.., "a ");
        }
        let is_article = ["a", "an"].contains(&word) && !named && part.ends_with(' ');
        article = is_article.then_some(out.len());
        out.push_str(if named { "•" } else { word });
        for c in part[word.len()..].chars() {
            match c.is_whitespace() {
                true if out.ends_with(' ') => {}
                true => out.push(' '),
                false => out.push(c),
            }
        }
    }
    out
}

#[test]
fn outputs_are_compared_by_words() {
    let same = |a: &str, b: &str| unnamed(a, ["U", "zebra9"]) == unnamed(b, ["U", "zebra9"]);
    assert!(same("the value is not an U.", "the value is not a zebra9."));
    assert!(same("a U and an apple", "a zebra9 and an apple"));
    assert!(!same("an apple", "a apple"));
    assert!(!same("an U or a V", "a zebra9 or an V"));
    assert!(!same("U is an UX", "zebra9 is a zebra9X"));
    assert!(!same("1 2", "12"));
    // A name that is an article itself: `A` renamed to `a`.
    let a = |text: &str| unnamed(text, ["A", "a"]);
    assert_eq!(a("A a"), a("a a"));
    assert_ne!(a("A a"), a("a"));
    assert!(!same("a b", "ab"));
    assert!(same("U { a: 1, b: 2 }", "zebra9 {\n  a: 1,\n  b: 2\n}"));
}

#[derive(Default)]
struct Count {
    ordinary: Replies,
    parameters: Replies,
    overload_refusals: AtomicUsize,
    wrong: Mutex<Vec<String>>,
}

#[derive(Default)]
struct Replies {
    /// Refused a new name because a use of the old one isn't understood.
    unclear: AtomicUsize,
    given: AtomicUsize,
    refused: AtomicUsize,
}

/// The names of the golden at `path`, each renamed twice.
fn go_through(path: &Path, count: &Count) {
    let text = std::fs::read_to_string(path)
        .expect("a golden")
        .replace("\r\n", "\n");
    let golden = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = tempfile::tempdir().expect("temp dir");
    let before = output(tmp.path(), &text).expect("a golden runs");
    let Names {
        declared,
        parameters,
        overloads,
        words,
    } = names(&text);
    let opened = tempfile::tempdir().expect("temp dir");
    let main = opened.path().join("main.velt");
    std::fs::write(&main, &text).expect("main");
    let uri = url(&main);
    let mut server = Server::start(opened.path());
    server.request(1, "initialize", json!({ "capabilities": {} }));
    server.notify("initialized", json!({}));
    let doc = json!({ "uri": uri, "languageId": "velt", "version": 1, "text": text });
    server.notify("textDocument/didOpen", json!({ "textDocument": doc }));
    let mut id = 1;
    // Append the parameters so the choice of a second name for every other declaration stays the same.
    for (i, (lo, old)) in declared.iter().chain(&parameters).enumerate() {
        let parameter = i >= declared.len();
        let replies = if parameter {
            &count.parameters
        } else {
            &count.ordinary
        };
        let is_error = |name: &str| name.ends_with("Error");
        let fresh = if is_error(old) { FRESH_ERROR } else { FRESH };
        let taken = (words.iter().cycle().skip(i * 7 + 3).take(words.len()))
            .find(|w| *w != old && is_error(w) == is_error(old));
        for new in [Some(fresh), taken.map(String::as_str)]
            .into_iter()
            .flatten()
        {
            id += 1;
            let params = json!({
                "textDocument": { "uri": uri },
                "position": position(&text, *lo),
                "newName": new,
            });
            let answer = server.request(id, "textDocument/rename", params);
            let wrong = |what: String| {
                let line = text[..*lo].matches('\n').count() + 1;
                let of = format!("{golden}:{line} `{old}` -> `{new}`: {what}");
                count.wrong.lock().unwrap().push(of);
            };
            let changes = &answer["result"]["changes"][&uri];
            if !changes.is_array() {
                replies.refused.fetch_add(1, Relaxed);
                let why = answer["error"]["message"].as_str().unwrap_or("no edit");
                if std::env::var_os("VELT_RENAME_PROGRAMS").is_some() {
                    let kind = if parameter {
                        format!(":{} type parameter", text[..*lo].matches('\n').count() + 1)
                    } else {
                        String::new()
                    };
                    eprintln!("{golden}{kind} `{old}` -> `{new}` refused: {why}");
                }
                // Type parameters have no symbol of their own in the editor yet (#8081).
                if parameter && why == "there is no symbol to rename here" {
                    continue;
                }
                // An overload signature as a whole can name its implementation. Count that
                // misleading reply only at its own type parameters (#8081).
                if overloads.get(lo).is_some_and(|f| {
                    why == format!("this is another name of `{f}`: rename it where it is exported")
                }) {
                    count.overload_refusals.fetch_add(1, Relaxed);
                    continue;
                }
                if new == fresh && why.contains(UNCLEAR) {
                    replies.unclear.fetch_add(1, Relaxed);
                } else if new == fresh && !REFUSED.iter().any(|w| why.contains(w)) {
                    wrong(format!("refused: {why}"));
                }
                continue;
            }
            replies.given.fetch_add(1, Relaxed);
            let after = applied(&text, changes);
            match output(tmp.path(), &after) {
                Ok(out) if unnamed(&out, [old, new]) == unnamed(&before, [old, new]) => {}
                Ok(out) => wrong(format!("prints\n{out}\nnot\n{before}\nas\n{after}")),
                Err(said) => wrong(format!("{said}\nin\n{after}")),
            }
        }
    }
    server.request(id + 1, "shutdown", Value::Null);
    server.notify("exit", Value::Null);
}

/// Why a name is not given a new one.
const REFUSED: &[&str] = &[
    "a program starts with",
    // A parameter that is a field.
    "is a field too",
    "names more than one thing",
    // A decorator.
    "cannot be renamed",
    // A name of std that is imported by it.
    "is declared in the standard library",
];

/// What the check doesn't say it knows the name in: the parts of a namespace, an alias a recursive one names.
/// Rather no than wrong, but seldom.
const UNCLEAR: &str = "would mean something else";

/// A comment that ends in `type` declares nothing of the line after it, and no keyword is a name.
#[test]
fn a_comment_declares_no_name() {
    let text = "// Read as the value type.\n\ntype Slot = number;\nconst one: Slot = 1; // the const\nlet two = one;\nconsole.log(\"the type of\", class {}, <const T>(x: T) => x);\nconst last = 1;\n";
    let declared = names(text).declared;
    let declared: Vec<_> = declared.iter().map(|(_, name)| name.as_str()).collect();
    assert_eq!(declared, ["Slot", "one", "two", "last"]);
    let text = "import { cycles } from \"velt/mem\";\nimport { m } from \"./m\";\nconst enum Kind { A }\nclass Base {}\nconst Dog = class extends Base {};\nconsole.log(cycles, m, Kind.A, Dog);\n";
    let declared: Vec<_> = names(text)
        .declared
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    assert_eq!(declared, ["m", "Kind", "Base", "Dog"]);
}

#[test]
fn the_scan_includes_type_parameters_but_not_type_arguments() {
    let text = "type Alias<A> = A[];\n\
        class Box<B> { map<M>(x: M): M { return x; } }\n\
        interface Face<I> { f<F>(x: F): I; }\n\
        type Callback = <C>(x: C) => C;\n\
        function identity<T, U extends T = T>(x: U): T { return x; }\n\
        const arrow = <const K>(x: K) => x;\n\
        const a = identity<number>(arrow(1));\n";
    let (_, errors) = velt_syntax::parse_file(FileId(0), text);
    assert!(errors.is_empty(), "{errors:?}");
    let names = names(text);
    let at = |prefix: &str, name: &str| {
        (
            text.find(prefix).unwrap() + prefix.len() - name.len(),
            name.to_string(),
        )
    };
    assert_eq!(
        names.parameters,
        [
            at("Alias<A", "A"),
            at("Box<B", "B"),
            at("map<M", "M"),
            at("Face<I", "I"),
            at("f<F", "F"),
            at("= <C", "C"),
            at("identity<T", "T"),
            at(", U", "U"),
            at("const K", "K"),
        ]
    );
    assert!(!names.declared.iter().any(|(_, name)| name == "K"));
}

#[test]
fn the_same_parameter_name_in_an_overload_and_its_body_is_tried_twice() {
    let text = "function pick<T>(v: T): T;\nfunction pick<T>(v: T): T { return v; }\n";
    let names = names(text);
    let at = text.find("<T>").unwrap() + 1;
    let body = text.rfind("<T>").unwrap() + 1;
    assert_eq!(names.parameters, [(at, "T".into()), (body, "T".into())]);
    assert_eq!(names.overloads, BTreeMap::from([(at, "pick".into())]));
}

#[test]
fn a_rename_that_is_given_is_right() {
    let programs = programs();
    let (next, count) = (AtomicUsize::new(0), Count::default());
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some(path) = programs.get(next.fetch_add(1, Relaxed)) {
                    go_through(path, &count);
                }
            });
        }
    });
    let (given, refused) = (
        count.ordinary.given.into_inner(),
        count.ordinary.refused.into_inner(),
    );
    eprintln!(
        "{} programs: {given} renames given, {refused} refused",
        programs.len()
    );
    let unclear = count.ordinary.unclear.into_inner();
    eprintln!("{unclear} of them a new name for something not understood");
    eprintln!(
        "type parameters: {} renames given, {} refused ({} unclear, {} named the overload)",
        count.parameters.given.into_inner(),
        count.parameters.refused.into_inner(),
        count.parameters.unclear.into_inner(),
        count.overload_refusals.into_inner()
    );
    assert!(unclear * 8 < given, "{unclear} unclear, {given} given");
    let wrong = count.wrong.into_inner().unwrap();
    assert!(
        wrong.is_empty(),
        "{}\n\n{}",
        wrong.len(),
        wrong.join("\n\n")
    );
    assert!(
        given > programs.len() && refused > 0,
        "{given} given, {refused} refused"
    );
}
