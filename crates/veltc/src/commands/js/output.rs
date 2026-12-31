//! The files of a page's script: one for each module, in one folder, named by what is in it and in
//! all it imports, so that a name never stands for two texts and may be kept for good.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use velt_syntax::ast::{self, ItemKind};

use super::Page;
use crate::driver::BuildError;

/// The list of what was written: `entry`, the page's first file; `files`, the name of each source's
/// module; `maps`, the source maps, which hold the sources, so that a server can keep them back;
/// `external`, what the modules import that isn't among them.
pub(super) const LIST: &str = "js.json";

pub(super) fn write(page: &Page, dir: &Path) -> Result<(), BuildError> {
    let names = names(page);
    let failed = |file: &Path, e: std::io::Error| {
        BuildError::Failed(format!("cannot write `{}`: {e}", file.display()))
    };
    std::fs::create_dir_all(dir).map_err(|e| failed(dir, e))?;
    let before = listed(dir);
    let mut list: BTreeMap<String, &String> = BTreeMap::new();
    let mut written: BTreeSet<String> = BTreeSet::new();
    for (i, name) in names.iter().enumerate() {
        let out = page.write(i, &|to| format!("./{}", names[to]));
        let text = format!("{}\n//# sourceMappingURL={name}.map\n", out.text.trim_end());
        for (name, text) in [(name.clone(), text), (format!("{name}.map"), out.map)] {
            let file = dir.join(&name);
            std::fs::write(&file, text).map_err(|e| failed(&file, e))?;
            written.insert(name);
        }
        list.insert(page.name(i), name);
    }
    // What an earlier build wrote and this one hasn't.
    for old in before.iter().filter(|n| !written.contains(*n)) {
        let _ = std::fs::remove_file(dir.join(old));
    }
    let imports = page.files.iter().flat_map(|f| &f.imports);
    let external: BTreeSet<&String> = (imports.filter(|(_, to)| to.is_none()))
        .map(|(spec, _)| spec)
        .collect();
    let json = serde_json::json!({
        "entry": names.first(),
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
fn names(page: &Page) -> Vec<String> {
    // Each as it is written with the names of its sources for what it imports, and with its own.
    let own: Vec<String> = (0..page.files.len())
        .map(|i| {
            let out = page.write(i, &|to| page.name(to));
            vpm::probe::content_hash([&page.name(i), "\0", &out.text].concat().as_bytes())
        })
        .collect();
    let name = |i: usize| {
        // Modules may import each other in a circle, so all that is reached counts at once.
        let mut reached = BTreeSet::new();
        let mut next = vec![i];
        while let Some(n) = next.pop() {
            if reached.insert(n) {
                next.extend(page.imports(n));
            }
        }
        reached.remove(&i);
        let mut others: Vec<&str> = reached.iter().map(|n| own[*n].as_str()).collect();
        others.sort_unstable();
        let all = [own[i].as_str(), &others.concat()].concat();
        let hash = vpm::probe::content_hash(all.as_bytes());
        let path = &page.sess.sm.get(page.files[i].file).path;
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        let stem: String = (stem.chars())
            .map(|c| if plain(c) { c } else { '_' })
            .collect();
        format!("{stem}-{}.js", &hash[..8])
    };
    (0..page.files.len()).map(name).collect()
}
