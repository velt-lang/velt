//! What a save changed in the program's own code (docs/internals/design/dev-warm-front-end.md
//! step 3, "A. Change detection"): the gate of the body-edit fast path. Each top-level definition
//! of the program's files is kept as its *shape* (its source text with every body cut out:
//! `velt_syntax::bodies`) and the text of each of those bodies, by name. A save then either
//! changed nothing, changed the bodies of some functions (and the names an import takes:
//! `import_names`) and nothing else, or changed something else (a signature, a type, an import, a
//! definition added or removed), which only the cold front end handles. Comparing source text is
//! conservative: a comment or a blank line inside a body counts as a body edit, and one inside a type or a
//! parameter list as another change. One between definitions changes no code, but the lines of what is
//! below it ([`PLACES`]).

mod import_names;
mod runs_once;
mod users;

use std::path::{Path, PathBuf};

use crate::driver::PLACES;
use std::cell::LazyCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use velt_common::{FileId, Span};
use velt_sema::interface::Change;
use velt_syntax::ast;

/// The program's own files, as [`classify`] compares them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// A file that a save left alone is the last snapshot's: the same one in memory, which is how
    /// a comparison passes over it.
    files: HashMap<PathBuf, Arc<File>>,
    /// Every other file of the build but std's (a fetched package's), by a hash of its text:
    /// any change to one is a change the body-edit fast path does not take.
    others: Vec<(PathBuf, u64)>,
}

/// One file: its definitions in order, and what lies outside them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct File {
    /// Its text, which a later snapshot of the same text reuses the parse of.
    src: String,
    defs: Vec<Def>,
    /// The text between and around the definitions, where it is more than comments and blanks.
    rest: String,
    /// The text of its top-level statements, which `rest` has too.
    script: Vec<String>,
    /// The items the parser made ([`made`]).
    made: Vec<String>,
}

/// One top-level definition.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Def {
    /// The definition's name (`greet`, `User`), or its kind and position for one without.
    name: String,
    /// Its text with every body cut out.
    shape: String,
    /// Its bodies by name (`greet`, `User.greet`, `User.constructor`, `const App` for each
    /// function literal in a variable's initializer).
    bodies: Vec<Body>,
    /// It is an import or a list of exports.
    import: bool,
    /// The names an import has in braces.
    names: Option<import_names::Names>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Body {
    name: String,
    text: String,
    /// `velt_syntax::bodies::Body::copied`.
    copied: bool,
}

/// What a save changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// Nothing in the program's own files.
    None,
    /// Only comments and blank lines between definitions.
    Comments,
    /// Only these function bodies (`greet`, `User.greet`), in file order, and the names a file's imports
    /// take (`velt_sema::IMPORTS`).
    Bodies(Vec<String>),
    /// Something else, the first such change said in words.
    Other(String),
}

impl std::fmt::Display for Edit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Edit::None => write!(f, "no change to the program's code"),
            Edit::Comments => write!(f, "comments and blank lines"),
            Edit::Bodies(names) => {
                let (imports, names): (Vec<&str>, Vec<&str>) =
                    (names.iter().map(String::as_str)).partition(|n| *n == velt_sema::IMPORTS);
                let imports = if imports.is_empty() {
                    ""
                } else {
                    "names imported, and "
                };
                write!(f, "{imports}the bodies of {}", names.join(", "))
            }
            Edit::Other(why) => write!(f, "{why}"),
        }
    }
}

impl Snapshot {
    /// The program's own files of a build: those under the root module's directory that are not
    /// std's, and those of the packages it uses by path (`velt_loader::is_edited_here`).
    pub fn of_build(sess: &crate::driver::Session, root: &Path) -> Snapshot {
        Snapshot::of_build_after(sess, root, None)
    }

    /// [`Snapshot::of_build`], each file whose text `prev` has as it is taken from `prev`
    /// without parsing it again. Whose file it is `prev` knows, too: that asks the system for the
    /// real path of each, and a program has thousands.
    pub fn of_build_after(
        sess: &crate::driver::Session,
        root: &Path,
        prev: Option<&Snapshot>,
    ) -> Snapshot {
        let std: HashSet<FileId> = sess.std_files.iter().copied().collect();
        let dir = LazyCell::new(|| own_dir(root));
        let std_root =
            LazyCell::new(|| velt_loader::std_root().and_then(|r| std::fs::canonicalize(r).ok()));
        let is_own = |path: &Path| {
            let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            // (Std's list of conditional imports is a file of std's that is no module.)
            let of_std = (std_root.as_ref()).is_some_and(|std| path.starts_with(std));
            !of_std && (path.starts_with(&*dir) || velt_loader::is_edited_here(&path))
        };
        let mut snapshot = Snapshot::default();
        let mut others = vec![];
        // Nor a file whose text is read on its first use: a std stub's (`all_std::add_stubs`),
        // whose text a snapshot would read for nothing.
        for (_, f) in (sess.sm.files()).filter(|(id, f)| !std.contains(id) && !f.is_deferred()) {
            let known = prev.and_then(|p| p.files.get(&f.path));
            let fetched = || prev.is_some_and(|p| p.is_other(&f.path));
            if known.is_none() && (fetched() || !is_own(&f.path)) {
                others.push(f);
                continue;
            }
            let kept = known.filter(|k| f.is_written(&k.src)).cloned();
            let file = kept.unwrap_or_else(|| Arc::new(File::of(&f.written())));
            snapshot.files.insert(f.path.clone(), file);
        }
        snapshot.others = (others.iter())
            .map(|f| {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                f.written().hash(&mut h);
                (f.path.clone(), h.finish())
            })
            .collect();
        snapshot.others.sort();
        snapshot
    }

    /// Is `path` a file of a fetched package here?
    fn is_other(&self, path: &Path) -> bool {
        (self.others.binary_search_by(|(p, _)| p.as_path().cmp(path))).is_ok()
    }

    /// The definitions of the given files (path, source), parsed on their own.
    pub fn of<'a>(files: impl IntoIterator<Item = (&'a Path, &'a str)>) -> Snapshot {
        Snapshot {
            files: (files.into_iter())
                .map(|(path, src)| (path.to_path_buf(), Arc::new(File::of(src))))
                .collect(),
            others: vec![],
        }
    }

    /// Takes `src` for the text of the own file `path`; `None` where that is none of these.
    pub fn replace(&mut self, path: &Path, src: &str) -> Option<()> {
        let file = self.files.get_mut(path)?;
        *file = Arc::new(File::of(src));
        Some(())
    }

    /// The program's own files.
    pub fn own(&self) -> impl Iterator<Item = &PathBuf> {
        self.files.keys()
    }

    /// Has this snapshot this very `file` at `path`, so that nothing of it can differ?
    fn shares(&self, path: &Path, file: &Arc<File>) -> bool {
        self.files.get(path).is_some_and(|f| Arc::ptr_eq(f, file))
    }
}

/// The directory of the root module, canonical: a bare file name (`velt dev main.velt`) is in the
/// working directory. (An empty path would canonicalize to nothing, and every file starts with it.)
fn own_dir(root: &Path) -> PathBuf {
    let dir = match root.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf())
}

impl File {
    fn of(src: &str) -> File {
        let (module, _, comments) = velt_syntax::parse_file_and_comments(FileId(0), src);
        // The text of `from..to`, where it isn't all comments and blanks.
        let code = |from: usize, to: usize| -> &str {
            let first = comments.partition_point(|c| (c.start as usize) < from);
            let mut at = from;
            let mut blank = true;
            for c in (comments[first..].iter()).take_while(|c| c.end as usize <= to) {
                blank &= src[at..c.start as usize].trim().is_empty();
                at = c.end as usize;
            }
            match blank && src[at..to].trim().is_empty() {
                true => "",
                false => &src[from..to],
            }
        };
        let mut file = File {
            src: src.to_string(),
            ..File::default()
        };
        // A comment at the top may name the JSX runtime of the file.
        file.made.extend(module.jsx_import_source.clone());
        let mut at = 0usize;
        // In source order, without the function the parser makes of the top-level statements
        // (`velt_syntax::is_script_main`, after the declarations and spanning them): the
        // statements are text outside the definitions, any edit of which the cold front end
        // takes.
        let script = |item: &ast::Item| matches!(&item.kind, ast::ItemKind::Function(f) if velt_syntax::is_script_main(&f.sig.name));
        let mut items: Vec<(usize, &ast::Item)> = (module.items.iter().enumerate())
            .filter(|(_, item)| !script(item))
            .collect();
        items.sort_by_key(|(_, item)| item.span.lo);
        for item in module.items.iter().filter(|item| script(item)) {
            if let ast::ItemKind::Function(f) = &item.kind {
                let text = |s: &ast::Stmt| src.get(s.span.lo as usize..s.span.hi as usize);
                // One made by the parser, of nothing: the whole file.
                let text = |s| text(s).filter(|t| !t.is_empty()).unwrap_or(src).to_string();
                file.script = f.body.stmts.iter().map(text).collect();
            }
        }
        for (i, item) in items {
            let (lo, hi) = (item.span.lo as usize, item.span.hi as usize);
            // One the parser made of text inside another: the constant `import.meta` reads, the list
            // of `export default function f`. Or its own import, empty at the start of the file.
            // Whether it is there is compared, its text with that of the item it is in.
            let own = matches!(&item.kind, ast::ItemKind::Import(i) if velt_syntax::is_synthesized_import(i));
            if let Some(made) = made(item).filter(|_| own || hi <= at) {
                file.made.push(made);
                continue;
            }
            if lo < at || hi <= at || hi > src.len() {
                // Definitions that overlap (a script's generated `main` spanning the file):
                // compare the whole text.
                file.rest = src.to_string();
                file.defs.clear();
                return file;
            }
            file.rest.push_str(code(at, lo));
            file.rest.push('\u{0}');
            at = hi;
            file.defs.push(Def::of(src, item, i));
        }
        file.rest.push_str(code(at, src.len()));
        file
    }
}

/// What an item the parser made is: the names it brings, and from where. `None` for one that isn't of
/// the kinds it makes inside another, whose text may be all there is to compare.
fn made(item: &ast::Item) -> Option<String> {
    match &item.kind {
        ast::ItemKind::Import(i) => {
            let names = i.names.iter().map(|n| n.alias.as_ref().unwrap_or(&n.name));
            let names: Vec<&str> = (names.chain(&i.namespace)).map(|n| &*n.name).collect();
            Some(format!("{} from {}", names.join(", "), i.from))
        }
        ast::ItemKind::Var(ast::VarDecl { pattern, .. }) => match &pattern.kind {
            ast::PatternKind::Ident(id) if id.name == ast::IMPORT_META => Some(id.name.to_string()),
            _ => None,
        },
        _ => None,
    }
}

impl Def {
    fn of(src: &str, item: &ast::Item, index: usize) -> Def {
        let name = match &item.kind {
            ast::ItemKind::Function(f) => f.sig.name.name.clone(),
            ast::ItemKind::Class(t) | ast::ItemKind::Struct(t) => t.name.name.clone(),
            ast::ItemKind::Var(ast::VarDecl { pattern, .. }) => match &pattern.kind {
                ast::PatternKind::Ident(id) => format!("const {}", id.name),
                _ => format!("#{index}"),
            },
            _ => format!("#{index}"),
        };
        let mut bodies: Vec<(String, Span, bool)> = (velt_syntax::bodies::bodies(src, item).iter())
            .map(|b| (velt_sema::body_name(&name, b.of), b.span, b.copied))
            .collect();
        // Bodies the parser recovered without a span, or out of the item: none of them.
        let (lo, hi) = (item.span.lo as usize, item.span.hi as usize);
        bodies.retain(|(_, s, _)| lo <= s.lo as usize && s.lo <= s.hi && s.hi as usize <= hi);
        bodies.sort_by_key(|(_, s, _)| s.lo);
        let mut shape = String::new();
        let mut at = lo;
        let mut texts = vec![];
        for (name, s, copied) in bodies {
            let (blo, bhi) = (s.lo as usize, s.hi as usize);
            if blo < at {
                continue;
            }
            shape.push_str(&src[at..blo]);
            shape.push_str("{…}");
            texts.push(Body {
                name,
                text: src[blo..bhi].to_string(),
                copied,
            });
            at = bhi;
        }
        shape.push_str(&src[at..hi]);
        Def {
            name,
            shape,
            bodies: texts,
            import: matches!(item.kind, ast::ItemKind::Import(_)),
            names: import_names::Names::of(src, item),
        }
    }
}

/// What changed from `old` to `new`.
pub fn classify(old: &Snapshot, new: &Snapshot) -> Edit {
    match located(old, new) {
        Err(why) => Edit::Other(why),
        Ok(changed) if changed.is_empty() => Edit::None,
        Ok(changed) if changed.iter().all(|(_, name)| name == PLACES) => Edit::Comments,
        Ok(changed) => {
            let names = changed.into_iter().map(|(_, name)| name);
            Edit::Bodies(names.filter(|n| n != PLACES).collect())
        }
    }
}

/// The function bodies changed from `old` to `new`, each with its file, in file order, and [`PLACES`] of a
/// file that is another without one; why not when something else changed. Where the names of a file's
/// imports changed, `velt_sema::IMPORTS` with the file, and the bodies that name them.
pub fn located(old: &Snapshot, new: &Snapshot) -> Result<Vec<(PathBuf, String)>, String> {
    if old.others != new.others {
        return Err("a file of a fetched package changed".into());
    }
    let apart = |of: &Snapshot, than: &Snapshot| -> Vec<PathBuf> {
        (of.files.iter().filter(|(p, f)| !than.shares(p, f)))
            .map(|(p, _)| p.clone())
            .collect()
    };
    let mut paths = apart(old, new);
    paths.extend(apart(new, old));
    paths.sort();
    paths.dedup();
    let mut changed = vec![];
    for path in paths {
        let (Some(a), Some(b)) = (old.files.get(&path), new.files.get(&path)) else {
            return Err(format!("{} was added or removed", path.display()));
        };
        if a.rest != b.rest || a.made != b.made || a.defs.len() != b.defs.len() {
            return Err(format!(
                "{}: a definition or import outside the functions changed",
                path.display()
            ));
        }
        // The names imported otherwise, where an import differs.
        let mut imported: Option<Vec<String>> = None;
        let before = changed.len();
        for (x, y) in a.defs.iter().zip(&b.defs) {
            if x.shape != y.shape {
                if let Some(names) = import_names::changed(x, y) {
                    imported.get_or_insert_default().extend(names);
                    continue;
                }
            }
            if x.name != y.name || x.shape != y.shape || x.bodies.len() != y.bodies.len() {
                return Err(format!("{}: `{}` changed", path.display(), y.name));
            }
            for (was, now) in x.bodies.iter().zip(&y.bodies) {
                if was.name != now.name {
                    return Err(format!("{}: `{}` changed", path.display(), y.name));
                }
                let edit = (path.clone(), now.name.clone());
                // (An initializer's function literals share its name.)
                if was.text != now.text && !changed.contains(&edit) {
                    changed.push(edit);
                }
            }
        }
        if let Some(names) = imported {
            let users = import_names::users(a, b, &names)
                .map_err(|why| format!("{}: {why}", path.display()))?;
            for body in [velt_sema::IMPORTS.to_string()].into_iter().chain(users) {
                let edit = (path.clone(), body);
                if !changed.contains(&edit) {
                    changed.push(edit);
                }
            }
        }
        if changed.len() == before && a.src != b.src {
            changed.push((path, PLACES.to_string()));
        }
    }
    Ok(changed)
}

/// The functions and methods whose text differs from `old` to `new`, in the files of the program
/// whose root module is `root`, whatever else changed: other functions differ only by what they
/// use. By the names the compiler gives them, with their module (`greet` in the root module,
/// `ui/user::User.greet`).
pub fn functions(old: &Snapshot, new: &Snapshot, root: &Path) -> Vec<String> {
    let mut out = vec![];
    let dir = own_dir(root);
    let canonical = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let main = canonical(root);
    for (path, file) in new.files.iter().filter(|(p, f)| !old.shares(p, f)) {
        let path_now = canonical(path);
        let below = path_now.strip_prefix(&dir).unwrap_or(&path_now);
        let below = below.to_string_lossy().replace('\\', "/");
        let module = velt_loader::module_path(&below);
        let named = |name: &String| match path_now == main {
            true => name.clone(),
            false => format!("{module}::{name}"),
        };
        let Some(before) = old.files.get(path) else {
            continue;
        };
        let defs: HashMap<&str, &Def> = before.defs.iter().map(|d| (&*d.name, d)).collect();
        for def in &file.defs {
            let Some(was) = defs.get(&*def.name) else {
                continue;
            };
            let bodies: HashMap<&str, &str> =
                (was.bodies.iter()).map(|b| (&*b.name, &*b.text)).collect();
            let other = def.shape != was.shape;
            let changed =
                (def.bodies.iter()).filter(|b| other || bodies.get(&*b.name) != Some(&&*b.text));
            out.extend(changed.map(|b| named(&b.name)));
        }
    }
    out
}

/// The function bodies a warm reload checks and lowers again: those changed from `base` (the kept
/// check's sources) to `new`, and those changed from `last` (the running version's) to `new`. A
/// body edited and then undone is the kept check's again, but not the running version's: its file
/// is lowered again all the same. With them, those that may hold a copy of the value of an edited
/// constant (`users`).
pub fn located_since(
    base: &Snapshot,
    last: Option<&Snapshot>,
    new: &Snapshot,
) -> Result<Vec<(PathBuf, String)>, String> {
    let mut found = located(base, new)?;
    if let Some(last) = last {
        for edit in located(last, new)? {
            if !found.contains(&edit) {
                found.push(edit);
            }
        }
    }
    let before: Vec<&Snapshot> = [base].into_iter().chain(last).collect();
    users::with_users(&before, new, found)
}

/// What the interface summaries (velt_sema `interface`, design step 3 "B") of the running and
/// the new version say of a body edit: whether everything but the edited functions' bodies kept
/// its interface, which is when the fast path would have been sound. Closures of an edited
/// function are its own: their interfaces may change. `None` for any other edit.
pub fn cutoff(edit: &Edit, changes: &[Change]) -> Option<String> {
    let Edit::Bodies(edited) = edit else {
        return None;
    };
    let edited: Vec<&str> = edited.iter().map(String::as_str).collect();
    let left: Vec<String> = (changes.iter())
        .filter(|c| !c.is_in_closure_of(&edited))
        .map(|c| c.to_string())
        .collect();
    const SHOWN: usize = 6;
    Some(match left.len() {
        0 => "the same interfaces: a body-edit fast path applies".to_string(),
        n if n <= SHOWN => format!("interfaces changed: {}", left.join(", ")),
        n => format!(
            "interfaces changed: {} and {} more",
            left[..SHOWN].join(", "),
            n - SHOWN
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(before: &str, after: &str) -> Edit {
        let p = Path::new("main.velt");
        classify(&Snapshot::of([(p, before)]), &Snapshot::of([(p, after)]))
    }

    const V1: &str = "import { helper } from \"./util\";

class User {
  name: string = \"a\";
  constructor(n: string) { this.name = n; }
  greet(): string { return `hi ${this.name}`; }
}

function twice(n: number): number {
  return n * 2;
}

function main() {
  console.log(new User(\"x\").greet(), twice(2), helper());
}
";

    #[test]
    fn nothing_changed() {
        assert_eq!(edit(V1, V1), Edit::None);
    }

    #[test]
    fn a_function_body_or_a_method_body() {
        let after = V1.replace("return n * 2;", "return n * 2 + 1;");
        assert_eq!(edit(V1, &after), Edit::Bodies(vec!["twice".into()]));
        let after = V1.replace("`hi ${this.name}`", "`hello ${this.name}`");
        assert_eq!(edit(V1, &after), Edit::Bodies(vec!["User.greet".into()]));
        let after = V1
            .replace("this.name = n;", "this.name = n + \"!\";")
            .replace("twice(2)", "twice(3)");
        let both = vec!["User.constructor".into(), "main".into()];
        assert_eq!(edit(V1, &after), Edit::Bodies(both));
    }

    /// The parser adds items of its own to a module with a `using`, an `import.meta`, an
    /// `import("m")` type or an `export default` before a declaration.
    #[test]
    fn a_body_in_a_file_with_items_of_the_parsers_own() {
        let main = || Edit::Bodies(vec!["main".into()]);
        for own in [
            "using d = new D();",
            "console.log(import.meta.url);",
            "let u: import(\"./util\").U | null = null;",
        ] {
            for first in ["", "// A comment.\n"] {
                let v = format!(
                    "{first}class D {{ [Symbol.dispose](): void {{}} }}
function main() {{
  {own}
  console.log(1);
}}
"
                );
                assert_eq!(edit(&v, &v.replace("log(1)", "log(2)")), main(), "{own}");
                // The first of them brings its import, which the running program may not have.
                let without = edit(&v.replace(own, ""), &v);
                assert!(matches!(without, Edit::Other(_)), "{own}");
                let another = edit(&v, &v.replace("./util", "./other"));
                assert_eq!(matches!(another, Edit::Other(_)), own.contains("util"));
            }
        }
        // Each declaration stays a definition of its own.
        let rest = "console.log(2);\nfunction g(): void { console.log(3); }\n";
        for (decl, body) in [
            ("function f() {\n  console.log(1);\n}\n", "f"),
            ("async function f() {\n  console.log(1);\n}\n", "f"),
            ("class C {\n  m() { console.log(1); }\n}\n", "C.m"),
        ] {
            let v = format!("export default {decl}{rest}");
            let names: Vec<String> = File::of(&v).defs.into_iter().map(|d| d.name).collect();
            assert_eq!(names, [&body[..1], "g"], "{decl}");
            let to = |a: &str, b: &str| edit(&v, &v.replace(a, b));
            assert_eq!(to("log(1)", "log(5)"), Edit::Bodies(vec![body.into()]));
            assert_eq!(to("log(3)", "log(5)"), Edit::Bodies(vec!["g".into()]));
            assert!(matches!(to("default ", ""), Edit::Other(_)));
        }
    }

    #[test]
    fn a_function_literal_in_an_initializer_is_a_body() {
        let v = "const App = component((n: number) => {\n  return n;\n}, 1);
const on = [() => 1, () => 2];
class T { static f = () => { return 3; }; }
const SPEED = 5;
";
        let bodies = |names: &[&str]| Edit::Bodies(names.iter().map(|s| s.to_string()).collect());
        let to = |a: &str, b: &str| edit(v, &v.replace(a, b));
        assert_eq!(to("return n;", "return n + 1;"), bodies(&["const App"]));
        assert_eq!(
            edit(
                v,
                &v.replace("() => 1", "() => 10")
                    .replace("() => 2", "() => 20")
            ),
            bodies(&["const on"])
        );
        assert_eq!(to("return 3;", "return 4;"), bodies(&["const T.f"]));
        // One that makes its value, or has no function literal, is a body as a whole.
        assert_eq!(to("= 5", "= [6, 7]"), bodies(&["const SPEED"]));
        assert_eq!(to("}, 1);", "}, 2);"), bodies(&["const App"]));
        for (a, b) in [
            ("App = component(", "App: Part = component("),
            ("SPEED = 5", "SPEED: number = 5"),
            ("() => 1", "(x) => 1"),
        ] {
            assert!(matches!(to(a, b), Edit::Other(_)), "{b}");
        }
    }

    #[test]
    fn a_body_edit_that_moves_later_definitions_is_still_one() {
        // Later definitions move down; their text, shape and bodies stay the same.
        let after = V1.replace("return n * 2;", "const m = n;\n  return m * 2;");
        assert_eq!(edit(V1, &after), Edit::Bodies(vec!["twice".into()]));
    }

    #[test]
    fn a_module_with_top_level_statements_still_has_body_edits() {
        // The parser puts the statements after the declarations; the edit is still a body's.
        let v = "const xs: number[] = [];\nfunction add(n: number) { xs.push(n); }\n\
                 for (const n of [1, 2]) add(n);\nfunction size(): number { return xs.length; }\n\
                 console.log(size());\n";
        let after = v.replace("return xs.length;", "return xs.length + 1;");
        assert_eq!(edit(v, &after), Edit::Bodies(vec!["size".into()]));
        let after = v.replace("[1, 2]", "[1, 3]");
        assert!(matches!(edit(v, &after), Edit::Other(_)));
    }

    #[test]
    fn everything_else_is_another_change() {
        let other = |after: String| matches!(edit(V1, &after), Edit::Other(_));
        assert!(other(V1.replace(
            "(n: number): number",
            "(n: number, k: number): number"
        )));
        assert!(other(
            V1.replace("name: string = \"a\";", "name: string = \"b\";")
        ));
        assert!(other(V1.replace("./util", "./other")));
        assert!(other(format!("{V1}\nfunction added() {{}}\n")));
        assert!(other(V1.replace("function twice", "function thrice")));
        // Code between definitions, whatever stands with it.
        let script = |s: &str| format!("{V1}\n{s}");
        for (a, b) in [
            ("let n = 1;\nn;\n", "let n = 1;\nn; // it\n"),
            ("f();\n", "f();\n\n"),
        ] {
            assert!(
                matches!(edit(&script(a), &script(b)), Edit::Other(_)),
                "{b}"
            );
        }
        // A comment that says where a file's elements come from.
        assert!(other(format!("// @jsxImportSource mine\n{V1}")));
    }

    #[test]
    fn a_comment_between_definitions_changes_no_code() {
        for (from, to) in [
            ("class User {", "// a comment\nclass User {"),
            ("class User {", "/* one\n   two */ class User {"),
            ("function twice", "/** Doc. */\n\n\nfunction twice"),
            ("import { helper }", "\n// The top.\nimport { helper }"),
            ("helper());\n}\n", "helper());\n}\n// The end.\n"),
        ] {
            let after = V1.replace(from, to);
            assert_eq!(edit(V1, &after), Edit::Comments, "{to}");
            assert_eq!(edit(&after, V1), Edit::Comments, "{to}");
            // Beside a body: that body.
            let body = after.replace("return n * 2;", "return n * 3;");
            assert_eq!(edit(V1, &body), Edit::Bodies(vec!["twice".into()]));
        }
        // A comment gone from between two, another come: still none of the code.
        let (a, b) = (
            V1.replace("class", "// x\nclass"),
            V1.replace("function twice", "// y\nfunction twice"),
        );
        assert_eq!(edit(&a, &b), Edit::Comments);
        // What looks like one is none.
        let v = "function f() { return 1; }\n\"// no\";\nfunction g() { return 2; }\n";
        assert!(matches!(edit(v, &v.replace("no", "yes")), Edit::Other(_)));
    }

    /// The names an import takes: with them the bodies that name one that comes or goes.
    #[test]
    fn the_names_of_an_import_are_an_edit() {
        let bodies = |names: &[&str]| Edit::Bodies(names.iter().map(|s| s.to_string()).collect());
        let to = |from: &str, to: &str| {
            assert!(V1.contains(from), "{from}");
            edit(V1, &V1.replace(from, to))
        };
        let import = velt_sema::IMPORTS;
        assert_eq!(to("{ helper }", "{ helper, more }"), bodies(&[import]));
        assert_eq!(to("{ helper }", "{\n  helper,\n}"), bodies(&[import]));
        assert_eq!(
            to("{ helper }", "{ more as helper }"),
            bodies(&[import, "main"])
        );
        assert_eq!(
            to("{ helper }", "{ helper, log }"),
            bodies(&[import, "main"])
        );
        for (from, now) in [
            // Named outside a body: a type, a parameter.
            ("{ helper }", "{ helper, string }"),
            ("{ helper }", "{ helper, n }"),
            ("{ helper }", "{ }"),
            ("{ helper }", "all, { helper }"),
            ("import { helper }", "import type { helper }"),
            ("import { helper }", "export { helper }"),
        ] {
            assert!(matches!(to(from, now), Edit::Other(_)), "{now}");
        }
        // A list of exports, and the root's statements.
        for rest in ["export { helper };\n", "helper();\n"] {
            let v = format!("{V1}{rest}");
            let out = edit(&v, &v.replace("{ helper } from", "{ more as helper } from"));
            assert!(matches!(out, Edit::Other(_)), "{rest}");
        }
    }

    #[test]
    fn a_file_added_or_removed_is_another_change() {
        let p = Path::new("main.velt");
        let q = Path::new("util.velt");
        let one = Snapshot::of([(p, V1)]);
        let two = Snapshot::of([(p, V1), (q, "export function helper() { return 1; }")]);
        assert!(matches!(classify(&one, &two), Edit::Other(_)));
    }

    #[test]
    fn a_body_edit_keeps_interfaces_unless_the_summaries_differ() {
        let edit = Edit::Bodies(vec!["twice".into(), "User.greet".into()]);
        let f = |n: &str| Change::Fn(n.to_string());
        let same = cutoff(
            &edit,
            &[f("twice::{closure#0}"), f("app::User.greet::{closure#2}")],
        );
        assert!(same.unwrap().starts_with("the same interfaces"));
        let changed = cutoff(&edit, &[f("twice"), f("thrice::{closure#0}")]).unwrap();
        assert_eq!(changed, "interfaces changed: twice, thrice::{closure#0}");
        let fact = cutoff(&edit, &[Change::Fact("declarations")]).unwrap();
        assert_eq!(fact, "interfaces changed: the program's declarations");
        let many: Vec<Change> = (0..8).map(|i| f(&format!("g{i}"))).collect();
        assert!(cutoff(&edit, &many).unwrap().ends_with("and 2 more"));
        assert_eq!(cutoff(&Edit::None, &[]), None);
        assert_eq!(cutoff(&Edit::Other("x".into()), &[]), None);
    }

    #[test]
    fn a_bare_root_file_name_is_in_the_working_directory() {
        let cwd = std::fs::canonicalize(".").expect("cwd");
        assert_eq!(own_dir(Path::new("main.velt")), cwd);
        assert_eq!(own_dir(Path::new("./main.velt")), cwd);
        assert!(!own_dir(Path::new("main.velt")).as_os_str().is_empty());
    }

    /// A snapshot reads no std stub's text (`all_std::add_stubs`, read on its first use), also
    /// one the build doesn't list as std's: it is no file of the program's or a package's.
    #[test]
    fn a_snapshot_reads_no_stub_text() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("main.velt");
        // On disk, as a build's files are: the program's own are told by their canonical path
        // (`own_dir`), which on Windows is not the path as given.
        std::fs::write(&root, "function main() {}\n").unwrap();
        let mut sess = crate::driver::Session::new();
        sess.sm.add(&root, "function main() {}\n");
        sess.sm.add("/opt/pkg/lib.velt", "export const x = 1;\n");
        let stub = (sess.sm).add_deferred("/opt/velt/std/x.velt", Box::new(|| Ok("x".into())));
        let snapshot = Snapshot::of_build(&sess, &root);
        assert!(sess.sm.get(stub).is_unread(), "the stub's text was read");
        let others: Vec<&Path> = snapshot.others.iter().map(|(p, _)| p.as_path()).collect();
        assert_eq!(others, [Path::new("/opt/pkg/lib.velt")]);
    }

    /// A snapshot after another holds that one's files where the text is the same, a comparison
    /// passes over those, and it finds what a snapshot taken on its own does.
    #[test]
    fn a_later_snapshot_shares_the_files_that_are_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let path = |name: &str| dir.path().join(name);
        let of = |a: &str, prev: Option<&Snapshot>| {
            let mut sess = crate::driver::Session::new();
            for (name, text) in [("main.velt", "function main() {}\n"), ("a.velt", a)] {
                std::fs::write(path(name), text).unwrap();
                sess.sm.add(path(name), text);
            }
            sess.sm.add("/opt/pkg/lib.velt", "export const x = 1;\n");
            Snapshot::of_build_after(&sess, &path("main.velt"), prev)
        };
        let first = of("function a() { return 1; }\n", None);
        let now = of("function a() { return 2; }\n", Some(&first));
        assert!(first.shares(&path("main.velt"), &now.files[&path("main.velt")]));
        assert!(!first.shares(&path("a.velt"), &now.files[&path("a.velt")]));
        assert_eq!(now, of("function a() { return 2; }\n", None));
        let edited = [(path("a.velt"), "a".to_string())];
        assert_eq!(located(&first, &now).unwrap(), edited);
        assert_eq!(functions(&first, &now, &path("main.velt")), ["a::a"]);
        // Undone, it is the first one's text again, in a file of its own.
        let back = of("function a() { return 1; }\n", Some(&now));
        assert_eq!(located(&first, &back).unwrap(), []);
        assert_eq!(located(&now, &back).unwrap(), edited);
    }
}
