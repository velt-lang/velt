//! The files of a page's script: one for each module, in one folder, named by what is in it and in
//! all it imports, so that a name never stands for two texts and may be kept for good.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use velt_js::{How, Tsx};
use velt_loader::Loaded;
use velt_syntax::ast::{self, ItemKind};

use super::reach::{gives, File, RUNTIME};
use crate::driver::{BuildError, BuildOptions, Session};

/// The list of what was written: `entry`, the page's first file; `files`, the name of each source's
/// module; `maps`, the source maps, which hold the sources, so that a server can keep them back;
/// `external`, what the modules import that isn't among them.
pub(super) const LIST: &str = "js.json";

pub(super) fn write(
    sess: &mut Session,
    opts: &BuildOptions,
    loaded: &Loaded,
    files: &[File],
    dir: &Path,
) -> Result<(), BuildError> {
    let names = names(sess, loaded, files);
    let failed = |file: &Path, e: std::io::Error| {
        BuildError::Failed(format!("cannot write `{}`: {e}", file.display()))
    };
    std::fs::create_dir_all(dir).map_err(|e| failed(dir, e))?;
    let before = listed(dir);
    let mut list: BTreeMap<String, String> = BTreeMap::new();
    let mut external: BTreeSet<&str> = BTreeSet::new();
    let mut written: BTreeSet<String> = BTreeSet::new();
    let mut errors = vec![];
    for f in files {
        let module = &loaded.modules[f.module];
        let source = sess.sm.get(module.file);
        let to: HashMap<&str, &String> = (f.imports.iter())
            .filter_map(|(spec, to)| Some((spec.as_str(), names.get(&(*to)?)?)))
            .collect();
        external.extend(
            f.imports
                .iter()
                .filter(|i| i.1.is_none())
                .map(|i| i.0.as_str()),
        );
        let how = How {
            tsx: form(loaded, files, f),
            specifier: &|spec| match to.get(spec) {
                Some(name) => format!("./{name}"),
                None => spec.to_string(),
            },
        };
        let out = match velt_js::written(&module.ast, source.text(), &how) {
            Ok(out) => out,
            Err(e) => {
                errors.extend(e);
                continue;
            }
        };
        let name = &names[&f.module];
        let shown = shown(opts, module, &source.path);
        let map = out.map.to_json(&shown, source.text(), &out.text);
        let text = format!("{}\n//# sourceMappingURL={name}.map\n", out.text.trim_end());
        for (name, text) in [(name.clone(), text), (format!("{name}.map"), map)] {
            let file = dir.join(&name);
            std::fs::write(&file, text).map_err(|e| failed(&file, e))?;
            written.insert(name);
        }
        list.insert(shown, name.clone());
    }
    sess.diagnostics.extend(errors);
    // What an earlier build wrote and this one hasn't.
    for old in before.iter().filter(|n| !written.contains(*n)) {
        let _ = std::fs::remove_file(dir.join(old));
    }
    let entry = files.first().map(|f| &names[&f.module]);
    let json = serde_json::json!({
        "entry": entry,
        "files": list,
        "maps": written.iter().filter(|n| n.ends_with(".map")).collect::<Vec<_>>(),
        "external": external,
    });
    let file = dir.join(LIST);
    let text = serde_json::to_string_pretty(&json).unwrap_or_default() + "\n";
    std::fs::write(&file, text).map_err(|e| failed(&file, e))
}

/// The modules and maps the list in `dir` names, of a build before.
fn listed(dir: &Path) -> BTreeSet<String> {
    let text = std::fs::read_to_string(dir.join(LIST)).unwrap_or_default();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let files = json["files"].as_object().into_iter().flatten();
    let names = files.filter_map(|(_, name)| name.as_str());
    // Only names a build gives: the list is a file anybody may have changed.
    let own = names.filter(|n| n.ends_with(".js") && !n.contains(['/', '\\', ':']));
    own.flat_map(|n| [n.to_string(), format!("{n}.map")])
        .collect()
}

/// `src/page.tsx` in the program's own package; `<package>/<module>` in another.
fn shown(opts: &BuildOptions, module: &velt_sema::SourceModule, path: &Path) -> String {
    if module.package.is_some() {
        return module.path.clone();
    }
    let above = opts.input.parent().unwrap_or(Path::new(""));
    let root = vpm::manifest::find_package_root(above).unwrap_or_else(|| above.to_path_buf());
    let absolute = |p: &Path| vpm::relpath::normalize(&vpm::relpath::absolute(p));
    vpm::relpath::relative(&absolute(path), &absolute(&root))
}

/// The form the TSX of `f` is written in: shapes when its runtime has `template`, `block` and
/// `child` and `spread`, else the calls every runtime has.
fn form(loaded: &Loaded, files: &[File], f: &File) -> Tsx<'static> {
    let runtime = f.imports.iter().find(|(spec, _)| spec == RUNTIME);
    let shapes = runtime.and_then(|(_, to)| *to).is_some_and(|to| {
        ["template", "block", "child", "spread"]
            .iter()
            .all(|n| gives(loaded, files, to, n))
    });
    match shapes {
        true => Tsx::Shapes(RUNTIME),
        false => Tsx::Calls(RUNTIME),
    }
}

/// Does `module` export a value `name` itself? (What `export *` brings in isn't looked at.)
pub(super) fn exports(module: &ast::Module, name: &str) -> bool {
    let is = |n: &ast::Ident| n.name == name;
    (module.items.iter())
        .filter(|i| i.exported)
        .any(|i| match &i.kind {
            ItemKind::Function(f) => is(&f.sig.name),
            ItemKind::Class(c) => is(&c.name),
            ItemKind::Enum(e) => is(&e.name),
            ItemKind::Var(v) => binds(&v.pattern, name),
            ItemKind::Import(i) if i.type_only || i.all => false,
            ItemKind::Import(i) => {
                let names = i.names.iter().filter(|n| !n.type_only);
                let mut given = names.map(|n| n.alias.as_ref().unwrap_or(&n.name));
                given.any(is) || i.namespace.as_ref().is_some_and(is)
            }
            _ => false,
        })
}

fn binds(p: &ast::Pattern, name: &str) -> bool {
    use ast::PatternKind as P;
    let rest = |r: &Option<ast::Ident>| r.as_ref().is_some_and(|r| r.name == name);
    match &p.kind {
        P::Ident(i) => i.name == name,
        P::Wildcard => false,
        P::Object { fields, rest: r } => fields.iter().any(|(_, p)| binds(p, name)) || rest(r),
        P::Array { elems, rest: r } => elems.iter().any(|p| binds(p, name)) || rest(r),
        P::Default { pattern, .. } => binds(pattern, name),
    }
}

/// The name of each module's file, `list-3f2a90c1.js`.
fn names(sess: &Session, loaded: &Loaded, files: &[File]) -> HashMap<usize, String> {
    let at: HashMap<usize, usize> = files
        .iter()
        .enumerate()
        .map(|(i, f)| (f.module, i))
        .collect();
    // Each as it is written with the names of its source for what it imports.
    let own: Vec<String> = files
        .iter()
        .map(|f| {
            let source = sess.sm.get(f.file).text();
            let how = How {
                tsx: form(loaded, files, f),
                specifier: &|spec| spec.to_string(),
            };
            let out = velt_js::written(&loaded.modules[f.module].ast, source, &how);
            let text = out.map(|w| w.text).unwrap_or_default();
            vpm::probe::content_hash(text.as_bytes())
        })
        .collect();
    let mut names = HashMap::new();
    for (i, f) in files.iter().enumerate() {
        // Modules may import each other in a circle, so all that is reached counts at once.
        let mut reached = BTreeSet::new();
        let mut next = vec![i];
        while let Some(n) = next.pop() {
            if reached.insert(n) {
                let to = files[n]
                    .imports
                    .iter()
                    .filter_map(|(_, to)| at.get(&(*to)?));
                next.extend(to);
            }
        }
        reached.remove(&i);
        let mut all = own[i].clone();
        let mut others: Vec<&String> = reached.iter().map(|n| &own[*n]).collect();
        others.sort();
        others.iter().for_each(|h| all += h);
        let hash = vpm::probe::content_hash(all.as_bytes());
        let stem = sess.sm.get(f.file).path.file_stem();
        let stem: String = (stem.unwrap_or_default().to_string_lossy().chars())
            .map(|c| {
                if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        names.insert(f.module, format!("{stem}-{}.js", &hash[..8]));
    }
    names
}
