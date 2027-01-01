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
mod more;
mod runs_once;
mod touched;
mod users;
mod written;

pub use touched::touched;

use std::path::{Path, PathBuf};

use crate::driver::{GONE, MORE, PLACES};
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
    /// Definitions in it overlap: `defs` has none, and `rest` is the whole text.
    whole: bool,
    /// The variables these statements change ([`written`]).
    changes: Vec<String>,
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
    /// Its text without the bodies of functions (`velt_syntax::bodies::outline`); empty for a
    /// function, whose shape says that.
    outline: String,
    /// It is an import or a list of exports.
    import: bool,
    is_function: bool,
    /// The names an import has in braces.
    names: Option<import_names::Names>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Body {
    name: String,
    text: String,
    /// `velt_syntax::bodies::Body::copied`.
    copied: bool,
    /// It is a constant's or a static field's initializer, or a function literal in it.
    of_value: bool,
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
        let (mut at, mut unnamed) = (0usize, 0);
        // In source order, without the function the parser makes of the top-level statements
        // (`velt_syntax::is_script_main`, after the declarations and spanning them): the
        // statements are text outside the definitions, any edit of which the cold front end
        // takes.
        let script = |item: &ast::Item| matches!(&item.kind, ast::ItemKind::Function(f) if velt_syntax::is_script_main(&f.sig.name));
        let mut items: Vec<&ast::Item> =
            (module.items.iter()).filter(|item| !script(item)).collect();
        items.sort_by_key(|item| item.span.lo);
        // `const A = 1, B = 2;` is an item for each, the first with all of the statement for its text: that ends
        // where the next one starts.
        let mut parts: Vec<(usize, ast::Item)> = vec![];
        for (k, pair) in items.windows(2).enumerate() {
            let (item, next) = (pair[0], pair[1].span.lo);
            if let ast::ItemKind::Var(v) = &item.kind {
                if next < item.span.hi && v.span.hi <= next {
                    let mut part = item.clone();
                    part.span.hi = next;
                    parts.push((k, part));
                }
            }
        }
        for (k, part) in &parts {
            items[*k] = part;
        }
        for item in module.items.iter().filter(|item| script(item)) {
            if let ast::ItemKind::Function(f) = &item.kind {
                let text = |s: &ast::Stmt| src.get(s.span.lo as usize..s.span.hi as usize);
                // One made by the parser, of nothing: the whole file.
                let text = |s| text(s).filter(|t| !t.is_empty()).unwrap_or(src).to_string();
                file.script = f.body.stmts.iter().map(text).collect();
                file.changes = written::by(&module, &f.body);
            }
        }
        for item in items {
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
                file.whole = true;
                return file;
            }
            file.rest.push_str(code(at, lo));
            file.rest.push('\u{0}');
            at = hi;
            file.defs.push(Def::of(src, item, &mut unnamed));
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
    /// `unnamed`: how many without a name were before it.
    fn of(src: &str, item: &ast::Item, unnamed: &mut usize) -> Def {
        let mut nth = || {
            *unnamed += 1;
            format!("#{unnamed}")
        };
        let name = match &item.kind {
            ast::ItemKind::Function(f) => f.sig.name.name.clone(),
            ast::ItemKind::Class(t) | ast::ItemKind::Struct(t) => t.name.name.clone(),
            ast::ItemKind::Var(ast::VarDecl { pattern, .. }) => match &pattern.kind {
                ast::PatternKind::Ident(id) => format!("const {}", id.name),
                _ => nth(),
            },
            ast::ItemKind::Interface(i) => format!("type {}", i.name.name),
            ast::ItemKind::TypeAlias(t) => format!("type {}", t.name.name),
            _ => nth(),
        };
        let of_value = |b: &velt_syntax::bodies::Body| {
            use velt_syntax::bodies::Owner;
            matches!(b.of, Owner::Variable(_) | Owner::Static(_))
        };
        let mut bodies: Vec<(String, Span, (bool, bool))> =
            (velt_syntax::bodies::bodies(src, item).iter())
                .map(|b| {
                    (
                        velt_sema::body_name(&name, b.of),
                        b.span,
                        (b.copied, of_value(b)),
                    )
                })
                .collect();
        // Bodies the parser recovered without a span, or out of the item: none of them.
        let (lo, hi) = (item.span.lo as usize, item.span.hi as usize);
        bodies.retain(|(_, s, _)| lo <= s.lo as usize && s.lo <= s.hi && s.hi as usize <= hi);
        bodies.sort_by_key(|(_, s, _)| s.lo);
        let mut shape = String::new();
        let mut at = lo;
        let mut texts = vec![];
        for (name, s, (copied, of_value)) in bodies {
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
                of_value,
            });
            at = bhi;
        }
        shape.push_str(&src[at..hi]);
        Def {
            name,
            shape,
            bodies: texts,
            outline: match &item.kind {
                ast::ItemKind::Function(_) => String::new(),
                _ => velt_syntax::bodies::outline(src, item),
            },
            import: matches!(item.kind, ast::ItemKind::Import(_)),
            is_function: matches!(item.kind, ast::ItemKind::Function(_)),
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
            let names = changed
                .iter()
                .map(|(_, name)| name.trim_start_matches([MORE, GONE]));
            let names = names.filter(|n| *n != PLACES).map(str::to_string);
            Edit::Bodies(names.collect())
        }
    }
}

/// The function bodies changed from `old` to `new`, each with its file, in file order, the definitions gone
/// and more ([`GONE`] and [`MORE`] before their names) after a file's others, and [`PLACES`] of a file that is another without
/// either; why not when something else changed. Where the names of a file's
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
        let paired = more::paired(a, b).filter(|_| a.made == b.made);
        let Some(more::Paired { both, more, gone }) = paired else {
            return Err(format!(
                "{}: a definition or import outside the functions changed",
                path.display()
            ));
        };
        // The names imported otherwise, where an import differs.
        let mut imported: Option<Vec<String>> = None;
        let before = changed.len();
        for (x, y) in both {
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
        changed.extend(
            gone.iter()
                .map(|d| (path.clone(), format!("{GONE}{}", d.name))),
        );
        changed.extend(
            more.iter()
                .map(|d| (path.clone(), format!("{MORE}{}", d.name))),
        );
        if changed.len() == before && a.src != b.src {
            changed.push((path, PLACES.to_string()));
        }
    }
    Ok(changed)
}

impl Snapshot {
    /// The module-level variables that the program's top-level statements changed when they ran, each file's by
    /// their names in it ([`written`]).
    pub fn changed_once(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .files
            .values()
            .flat_map(|f| f.changes.clone())
            .collect();
        names.sort();
        names.dedup();
        names
    }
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
    more::has_no_name_used((base, new), &found)?;
    if let Some(last) = last {
        let (last, more) = last.without_more(base);
        for (path, name) in located(&last, new)?.into_iter().chain(more) {
            // One that the running version is without and the kept check has: all of it is an edit.
            let there = (base.files.get(&path).zip(name.strip_prefix(MORE)))
                .and_then(|(f, name)| f.defs.iter().find(|d| d.name == name));
            let names: Vec<String> = match there {
                Some(d) => d.bodies.iter().map(|b| b.name.clone()).collect(),
                None => vec![name],
            };
            for name in names {
                let edit = (path.clone(), name);
                if !found.contains(&edit) {
                    found.push(edit);
                }
            }
        }
    }
    // One that is new to the kept check is all new.
    let new_ones: Vec<(PathBuf, String)> = (found.iter())
        .filter_map(|(p, n)| Some((p.clone(), n.strip_prefix(MORE)?.to_string())))
        .collect();
    found.retain(|e| !new_ones.contains(e));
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
mod tests;
