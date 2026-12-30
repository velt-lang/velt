//! Who imports a name that a rename gives another: the files outside the document's program, open or
//! below the workspace's folders. The rename doesn't change them, so with one it is refused.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use velt_syntax::ast;

use super::Server;
use crate::code_actions::exports::{imports_of, names_module};
use crate::documents::uri_to_path;
use crate::imports::same_file;

/// At most this many files are named in the refusal.
const NAMED: usize = 3;

impl Server<'_> {
    /// Refuses a rename that takes the names `lost` from the exports of modules, if a file other than those
    /// it reaches, `inside`, imports one.
    pub(super) fn no_importer_is_left(
        &mut self,
        lost: Vec<(PathBuf, String)>,
        inside: Vec<(PathBuf, Vec<ast::Import>)>,
    ) -> Result<(), String> {
        let Some((_, name)) = lost.first() else {
            return Ok(());
        };
        let name = name.clone();
        let open: BTreeMap<PathBuf, Vec<ast::Import>> = (self.docs.uris().iter())
            .filter_map(|uri| {
                let imports = imports_of(&self.current(uri)?.module().ast);
                Some((uri_to_path(uri), imports))
            })
            .collect();
        let loader = self.loader;
        let names = |from: &Path, spec: &str, module: &Path| match loader.resolve_module(spec, from)
        {
            Some(file) => same_file(&file, module),
            None => !loader.resolves_modules() && names_module(from, spec, module),
        };
        let on_disk = self.disk_symbols.imports(&self.roots);
        let mut files: BTreeMap<&Path, &[ast::Import]> = on_disk.collect();
        files.extend(open.iter().map(|(p, i)| (p.as_path(), i.as_slice())));
        files.extend(inside.iter().map(|(p, i)| (p.as_path(), i.as_slice())));

        // A module that exports all of another gives the name on.
        let mut lost = lost;
        let mut found: Vec<&Path> = vec![];
        let mut next = 0;
        while next < lost.len() {
            let (module, name) = lost[next].clone();
            next += 1;
            for (path, imports) in &files {
                let of_module = |i: &&ast::Import| {
                    let takes = i.names.iter().any(|n| n.name.name == name);
                    (takes || i.all || i.namespace.is_some()) && names(path, &i.from, &module)
                };
                for import in imports.iter().filter(of_module) {
                    let given = (path.to_path_buf(), name.clone());
                    match import.all && import.namespace.is_none() {
                        true if !lost.contains(&given) => lost.push(given),
                        true => {}
                        false => found.push(path),
                    }
                }
            }
        }
        found.sort_unstable();
        found.dedup();
        found.retain(|path| !inside.iter().any(|(p, _)| p == path));
        if !found.is_empty() {
            // What the rename reaches may have another path here, below a link.
            let real = |path: &Path| path.canonicalize().ok();
            let reached: HashSet<PathBuf> = inside.iter().filter_map(|(p, _)| real(p)).collect();
            found.retain(|path| !real(path).is_some_and(|p| reached.contains(&p)));
        }
        if found.is_empty() {
            return Ok(());
        }
        let shown = |path: &&Path| {
            let below = self.roots.iter().find_map(|r| path.strip_prefix(r).ok());
            format!("`{}`", below.unwrap_or(path).display())
        };
        let mut named: Vec<String> = found.iter().take(NAMED).map(shown).collect();
        if found.len() > NAMED {
            named.push(format!("{} more", found.len() - NAMED));
        }
        Err(format!(
            "`{name}` is exported, and a rename from here would not reach the files that import it: {}",
            named.join(", ")
        ))
    }
}
