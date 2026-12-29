//! The warning of an error written as a type argument (`Promise<T, MyError>`, velt_sema
//! `error_arguments`) in the files of a fetched package: one line for the package, since its user can't
//! mend it, and a build with it would repeat one for each of its files.

use super::{BuildOptions, Session};

/// Leaves that line of the warnings the check gave `sess`.
pub(super) fn settle(sess: &mut Session, opts: &BuildOptions) {
    let (sm, packages) = (&sess.sm, opts.packages.as_ref());
    velt_sema::error_arguments_by_package(&mut sess.diagnostics, |file| {
        let path = &sm.get(file).path;
        let package = packages?.package_of(path).filter(|p| p.fetched)?;
        let version = vpm::Manifest::installed_at(&package.root).map(|m| m.package.version);
        Some(match version {
            Ok(v) if !v.is_empty() => format!("{} {v}", package.name),
            _ => package.name.clone(),
        })
    });
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::driver::{check_with, BuildOptions, CheckScope, Session};

    fn manifest(name: &str, version: &str) -> String {
        format!(
            "import type {{ Package }} from \"velt/package\";\nexport const pkg: Package = {{ name: \"{name}\", version: \"{version}\" }};\n"
        )
    }

    /// The warnings of a program with a package of two files, each naming errors in types, as it does.
    fn warnings(fetched: bool) -> Vec<String> {
        let tmp = tempfile::tempdir().unwrap();
        let write = |file: &str, text: &str| {
            let path = tmp.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("app/package.velt", &manifest("app", "1.0.0"));
        write("db/package.velt", &manifest("db", "0.3.1"));
        write("db/src/lib.velt", "export { a } from \"./a\";\nexport async function b(): Promise<number, Error> { return 2; }\n");
        write(
            "db/src/a.velt",
            "export async function a(): Promise<number, Error> { return 1; }\n",
        );
        write("app/src/main.velt", "import { a, b } from \"db\";\nasync function own(): Promise<number, Error> { return (await a()) + (await b()); }\nconsole.log(await own());\n");
        let mut graph = vpm::PackageGraph::default();
        let db = tmp.path().join("db");
        graph.add(
            "app",
            &tmp.path().join("app"),
            BTreeMap::from([("db".to_string(), db.clone())]),
        );
        graph.add("db", &db, BTreeMap::new()).fetched = fetched;
        let opts = BuildOptions {
            input: tmp.path().join("app/src/main.velt"),
            packages: Some(graph),
            ..Default::default()
        };
        let mut sess = Session::new();
        let checked = check_with(&mut sess, &opts, &CheckScope::default());
        assert!(checked.is_ok(), "{}", sess.render_diagnostics());
        sess.diagnostics.iter().map(|d| d.message.clone()).collect()
    }

    #[test]
    fn a_fetched_package_is_warned_of_in_one_line() {
        let all = warnings(true);
        let of_db = all
            .iter()
            .filter(|m| m.contains("the package `db 0.3.1` names errors in types"));
        assert_eq!((of_db.count(), all.len()), (1, 2), "{all:#?}");
    }

    /// One that is the user's own to mend (a path dependency) is, file by file.
    #[test]
    fn a_package_by_its_path_is_warned_of_at_each_file() {
        let all = warnings(false);
        assert!(
            all.iter()
                .all(|m| m.starts_with("no type names its errors")),
            "{all:#?}"
        );
        assert_eq!(all.len(), 3, "{all:#?}");
    }
}
