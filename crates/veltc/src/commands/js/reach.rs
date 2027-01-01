//! Which files a page's script holds, and why each may be there.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use velt_common::{Diagnostic, FileId, Span};
use velt_js::{How, Tsx};
use velt_loader::{Loaded, PackageResolver};
use vpm::imports::{Variant, BROWSER, DEFAULT};

use crate::driver::{BuildOptions, Session};

/// What the runtime of a module's TSX is called before its place is known.
pub(super) const RUNTIME: &str = "\0jsx-runtime";

/// A file of the script.
pub(super) struct File {
    /// Its module in the load.
    pub module: usize,
    pub file: FileId,
    /// What it imports once written: the specifier, and which of the files it names (`None`: a package
    /// that is left for whoever joins the modules).
    pub imports: Vec<(String, Option<usize>)>,
}

pub(super) struct Reached {
    /// The first is the page's.
    pub files: Vec<File>,
    /// Those that must mean the same in Velt and in JavaScript: what the package's program has too, and
    /// every `.velt` file that is not itself what a `#name` gives to a page.
    pub shared: Vec<PathBuf>,
    pub errors: Vec<Diagnostic>,
}

struct Walk<'a> {
    sess: &'a Session,
    packages: Option<&'a vpm::PackageGraph>,
    loaded: &'a Loaded,
    /// For each module reached: the module that imports it, and where.
    from: HashMap<usize, (usize, Span)>,
    /// What each module reached takes of others, by name.
    takes: HashMap<usize, Vec<velt_js::Imported>>,
    errors: Vec<Diagnostic>,
}

pub(super) fn from_entry(sess: &Session, opts: &BuildOptions, loaded: &Loaded) -> Reached {
    let mut walk = Walk {
        sess,
        packages: opts.packages.as_ref(),
        loaded,
        from: HashMap::new(),
        takes: HashMap::new(),
        errors: vec![],
    };
    let index: HashMap<&str, usize> = (loaded.modules.iter().enumerate())
        .map(|(i, m)| (m.path.as_str(), i))
        .collect();
    let mut files: Vec<File> = vec![];
    // Reached by imports that the program has as well, from a file that is no page's own.
    let mut shared: HashMap<usize, bool> = HashMap::from([(loaded.root, false)]);
    let mut queue = VecDeque::from([loaded.root]);
    let start = Span::new(loaded.modules[loaded.root].file, 0, 0);
    walk.other_build_s(loaded.root, loaded.root, start);
    while let Some(m) = queue.pop_front() {
        let module = &loaded.modules[m];
        let own_page = m != loaded.root && !shared[&m];
        let mut imports = vec![];
        for (spec, span) in walk.specifiers(m) {
            let named = match spec == RUNTIME {
                true => module.jsx_runtime.as_deref(),
                false => (module.imports.iter())
                    .find(|(s, _)| *s == spec)
                    .map(|(_, path)| path.as_str()),
            };
            let Some(&to) = named.and_then(|path| index.get(path)) else {
                if walk.is_left(m, &spec, span) {
                    imports.push((spec, None));
                }
                continue;
            };
            let new = !shared.contains_key(&to);
            if new {
                walk.from.insert(to, (m, span));
                queue.push_back(to);
            }
            let program_s = !own_page && walk.variant(m, &spec) != Some(BROWSER);
            if walk.variant(m, &spec).is_none() {
                walk.other_build_s(m, to, span);
            }
            // A file met first as the page's own may turn out to be shared.
            let known = shared.entry(to).or_insert(false);
            if program_s && !*known {
                *known = true;
                if !new {
                    queue.push_back(to);
                }
            }
            imports.push((spec, Some(to)));
        }
        if !files.iter().any(|f| f.module == m) {
            files.push(File {
                module: m,
                file: module.file,
                imports,
            });
        }
    }
    // From places in the load to places among the files.
    let at: HashMap<usize, usize> = (files.iter().enumerate())
        .map(|(i, f)| (f.module, i))
        .collect();
    for (_, to) in files.iter_mut().flat_map(|f| &mut f.imports) {
        *to = to.and_then(|to| at.get(&to).copied());
    }
    walk.missing_names(&files);
    // A file met first as the page's own and then as shared is looked at twice.
    let mut said = HashSet::new();
    walk.errors
        .retain(|e| said.insert((e.message.clone(), e.labels.first().map(|l| l.span))));
    let own = |f: &File| loaded.modules[f.module].package.is_none();
    let is_velt = |f: &File| walk.path(f.module).extension().is_some_and(|e| e == "velt");
    let shared = (files.iter())
        .filter(|f| own(f) && shared[&f.module] || is_velt(f) && !walk.is_page_s(f.module))
        .map(|f| walk.path(f.module).to_path_buf())
        .collect();
    Reached {
        files,
        shared,
        errors: walk.errors,
    }
}

impl Walk<'_> {
    fn path(&self, m: usize) -> &Path {
        &self.sess.sm.get(self.loaded.modules[m].file).path
    }

    /// What module `m` still imports once it is written, each with its place.
    fn specifiers(&mut self, m: usize) -> Vec<(String, Span)> {
        let module = &self.loaded.modules[m];
        let kept = std::cell::RefCell::new(vec![]);
        let how = How {
            tsx: Tsx::Calls(RUNTIME),
            specifier: &|s| {
                kept.borrow_mut().push(s.to_string());
                String::new()
            },
            small: None,
        };
        let source = self.sess.sm.get(module.file).text();
        match velt_js::written(&module.ast, source, &how) {
            Ok(written) => {
                self.takes.insert(m, written.imports);
            }
            Err(errors) => self.errors.extend(errors),
        }
        let mut kept = kept.into_inner();
        kept.sort();
        kept.dedup();
        let place = |spec: &String| {
            let written = self.takes.get(&m).into_iter().flatten();
            let at = written.filter(|i| i.from == *spec).map(|i| i.span);
            at.min_by_key(|s| s.lo)
                .unwrap_or(Span::new(module.file, 0, 0))
        };
        kept.into_iter().map(|s| (s.clone(), place(&s))).collect()
    }

    /// The variants of the `#name` that `spec` is in module `m`, and the package's root.
    fn variants(&self, m: usize) -> Option<velt_loader::PackageImports> {
        PackageResolver::imports(self.packages?, self.path(m))
    }

    /// The condition of the variant that module `m` gets for `spec`; `None`: no `#name`.
    fn variant(&self, m: usize, spec: &str) -> Option<&'static str> {
        if !vpm::imports::is_specifier(spec) {
            return None;
        }
        let of = self.variants(m)?;
        let page = |v: &Variant| v.condition == BROWSER;
        Some(match of.map.get(spec)?.iter().any(page) {
            true => BROWSER,
            false => DEFAULT,
        })
    }

    /// Is module `m` what a `#name` of its package gives to `browser`, or the page's first file?
    fn is_page_s(&self, m: usize) -> bool {
        let Some(of) = self.variants(m).filter(|_| m != self.loaded.root) else {
            return m == self.loaded.root;
        };
        let mut variants = of.map.values().flatten();
        variants.any(|v| v.condition == BROWSER && same_file(&of.root, v, self.path(m)))
    }

    /// Reports module `to`, which `m` imports by its path, when its package gives it to another
    /// build alone: a server's half has no place in a page.
    fn other_build_s(&mut self, m: usize, to: usize, span: Span) {
        let Some(of) = self.variants(to) else { return };
        let is = |v: &&Variant| same_file(&of.root, v, self.path(to));
        let mut other = None;
        for (name, variants) in &of.map {
            let page = [BROWSER.to_string(), DEFAULT.to_string()];
            let chosen = vpm::imports::select(variants, &page);
            if chosen.is_some_and(|v| is(&v)) {
                return;
            }
            if let Some(v) = variants.iter().find(is) {
                other.get_or_insert((name.clone(), v.condition.clone()));
            }
        }
        if let Some((name, condition)) = other {
            let shown = self.shown(to);
            let message =
                format!("`{shown}` is the `{condition}` file of `{name}`: it is no part of a page");
            let error = Diagnostic::error(message, span)
                .with_note(format!("import `{name}`, which gives a page its own file"));
            let error = self.with_way(error, m);
            self.errors.push(error);
        }
    }

    /// Reports each name that a module takes of another that hasn't it: the page wouldn't start. (A
    /// program has the other file of a `#name`, so its check can't know.)
    fn missing_names(&mut self, files: &[File]) {
        let mut errors = vec![];
        for f in files {
            let to = |spec: &str| (f.imports.iter()).find(|i| i.0 == spec).and_then(|i| i.1);
            for import in self.takes.get(&f.module).into_iter().flatten() {
                let Some(to) = to(&import.from) else { continue };
                for (name, span) in &import.names {
                    if gives(self.loaded, files, to, name) {
                        continue;
                    }
                    let shown = self.shown(files[to].module);
                    let message = format!("`{shown}` has no `{name}` that a page can import");
                    let error = Diagnostic::error(message, *span)
                        .with_note("a type goes with `import type` or `export type`");
                    errors.push(self.with_way(error, f.module));
                }
            }
        }
        self.errors.extend(errors);
    }

    /// Is `spec`, which names no file of the load, one of a package that whoever joins the modules
    /// finds? Else it is reported.
    fn is_left(&mut self, m: usize, spec: &str, span: Span) -> bool {
        // The load said why a file is missing.
        if spec.starts_with(['.', '#', '/']) {
            return false;
        }
        let std = spec.starts_with(velt_common::std_modules::SPECIFIER_PREFIX);
        if !std && spec != RUNTIME {
            return true;
        }
        if !std && self.has_own_runtime(m) {
            // It wasn't found, and the load said so.
            return false;
        }
        let error = if std {
            let message = format!("`{spec}` is Velt's standard library, which a page hasn't");
            Diagnostic::error(message, span).with_note(
                "`import type` takes its types; what it does comes from the server, or from a \
                 `#name` with a `browser` file",
            )
        } else {
            let message = "the TSX here has no runtime for a page";
            Diagnostic::error(message, span).with_note(
                "set `jsx: { importSource: \"…\" }` in package.velt to a package whose \
                 `jsx-runtime` a page can run",
            )
        };
        let error = self.with_way(error, m);
        self.errors.push(error);
        false
    }

    /// Is the TSX of module `m` for another runtime than std's?
    fn has_own_runtime(&self, m: usize) -> bool {
        let written = self.loaded.modules[m].ast.jsx_import_source.clone();
        let source = written.or_else(|| self.packages?.jsx_import_source(self.path(m)));
        source.is_some_and(|s| !s.starts_with(velt_common::std_modules::SPECIFIER_PREFIX))
    }

    /// `main.tsx -> list.tsx -> books.velt`: how the page gets to module `m`.
    fn with_way(&self, error: Diagnostic, m: usize) -> Diagnostic {
        let mut way = vec![self.shown(m)];
        let mut at = m;
        while let Some((from, _)) = self.from.get(&at) {
            way.push(self.shown(*from));
            at = *from;
        }
        way.reverse();
        match way.len() {
            1 => error,
            _ => error.with_note(format!("in the page by {}", way.join(" -> "))),
        }
    }

    /// The file of module `m`, from the current directory when it is below it.
    fn shown(&self, m: usize) -> String {
        let path = vpm::relpath::normalize(&vpm::relpath::absolute(self.path(m)));
        let below = (std::env::current_dir().ok())
            .map(|dir| vpm::relpath::relative(&path, &vpm::relpath::absolute(&dir)))
            .filter(|p| !p.starts_with("../"));
        below.unwrap_or_else(|| velt_common::shown::shown(&path).to_string())
    }
}

/// Is `path` the file that variant `v` of a package at `root` names?
fn same_file(root: &Path, v: &Variant, path: &Path) -> bool {
    let plain = |p: &Path| vpm::relpath::normalize(&vpm::relpath::absolute(p));
    plain(&root.join(v.target.trim_start_matches("./"))) == plain(path)
}

/// Has file `i` a value `name` to give?
pub(super) fn gives(loaded: &Loaded, files: &[File], i: usize, name: &str) -> bool {
    gives_unseen(loaded, files, i, name, &mut vec![])
}

fn gives_unseen(
    loaded: &Loaded,
    files: &[File],
    i: usize,
    name: &str,
    seen: &mut Vec<usize>,
) -> bool {
    if seen.contains(&i) {
        return false;
    }
    seen.push(i);
    let ast = &loaded.modules[files[i].module].ast;
    if super::output::exports(ast, name) {
        return true;
    }
    // `export * from`: of a package that isn't here, nobody can tell.
    let mut all = ast.items.iter().filter_map(|i| match &i.kind {
        velt_syntax::ast::ItemKind::Import(i) if i.all && !i.type_only => Some(&i.from),
        _ => None,
    });
    all.any(|from| {
        let to = (files[i].imports.iter()).find(|(spec, _)| spec == from);
        match to.and_then(|(_, to)| *to) {
            Some(to) => name != "default" && gives_unseen(loaded, files, to, name, seen),
            None => name != "default",
        }
    })
}
