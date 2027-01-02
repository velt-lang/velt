use super::{imported, Texts, MOST_FILES};

fn texts(files: &[(&str, &str)]) -> Texts {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let root = files[0].1.to_string();
    let imported = imported(&root, dir.path());
    Texts { root, imported }
}

/// What brings much of std is found in a file the root file imports, and in one that one imports: by its name
/// with and without an ending, and in a folder. Each file is read once, also where two import each other.
#[test]
fn the_files_a_program_imports_are_read_for_what_they_name() {
    let much = "import { a } from \"../a\";\nexport const b = JSON.parse(\"1\");\n";
    let found = texts(&[
        ("main.velt", "import { a } from \"./a\";\nconsole.log(a);\n"),
        ("a.ts", "import { b } from './deep';\nexport const a = b;\n"),
        ("deep/index.velt", much),
    ]);
    assert_eq!(found.imported.len(), 2);
    assert!(found.name_much(false) && !found.name_much(true));
    let with_ending = texts(&[
        ("main.velt", "import \"./a.velt\";\n"),
        ("a.velt", "export const r = /a+/;\n"),
    ]);
    assert!(with_ending.name_much(true));
}

/// Packages, std's modules, and files nothing imports are left alone; one that isn't there is no matter.
#[test]
fn only_files_an_import_names_are_read() {
    let found = texts(&[
        (
            "main.velt",
            "import { readFile } from \"velt/fs\";\nimport { x } from \"./gone\";\nconst s = \"from \";\n",
        ),
        ("other.velt", "export const r = /a+/;\n"),
    ]);
    assert!(found.imported.is_empty() && !found.name_much(true));
}

/// A program of more files than are read ends there.
#[test]
fn no_more_than_so_many_files_are_read() {
    let names: Vec<String> = (0..MOST_FILES + 9).map(|k| format!("m{k}.velt")).collect();
    let root: String = (names.iter())
        .map(|n| format!("import \"./{n}\";\n"))
        .collect();
    let mut files = vec![("main.velt", root.as_str())];
    files.extend(names.iter().map(|n| (n.as_str(), "// nothing\n")));
    assert_eq!(texts(&files).imported.len(), MOST_FILES);
}
