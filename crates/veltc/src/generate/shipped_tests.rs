use super::*;

/// A host's source, as `run.rs` writes it.
const SOURCE: &str = r#"import { serve } from "velt/generate";
import * as g0 from "velt/json/generate";

function main() {
  serve([
    { key: "velt/json/generate", fn: "read", run: g0.read },
    { key: "velt/json/generate", fn: "write", run: g0.write },
  ]);
}
"#;

fn needs(functions: &[&str]) -> Vec<(String, String)> {
    (functions.iter())
        .map(|f| ("velt/json/generate".to_string(), f.to_string()))
        .collect()
}

/// [`find_in`] for a program that needs `read`, by compiler `compiler`.
fn found(dir: &Path, std_root: &Path, compiler: &str) -> Option<(PathBuf, Vec<String>)> {
    find_in(
        &Check::new(None),
        dir,
        &needs(&["read"]),
        std_root,
        compiler,
    )
}

/// A std of two files and a host directory written from it by [`write`].
fn shipped() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let std_root = tmp.path().join("std");
    std::fs::create_dir_all(std_root.join("json")).unwrap();
    let a = std_root.join("json").join("generate.velt");
    let b = std_root.join("generate.velt");
    std::fs::write(&a, "export function a() {}\n").unwrap();
    std::fs::write(&b, "export function b() {}\n").unwrap();
    let built = tmp.path().join("built");
    std::fs::write(&built, b"host bytes").unwrap();
    let inputs = vec![
        crate::driver::std_cache::prebuilt::file_entry(&a, "export function a() {}\n"),
        crate::driver::std_cache::prebuilt::file_entry(&b, "export function b() {}\n"),
        "probe ./x\t/somewhere".to_string(),
    ];
    let dir = write(&tmp.path().join("out"), SOURCE, &built, &inputs, &std_root).unwrap();
    (tmp, std_root, dir)
}

#[test]
fn manifest_round_trips_and_a_cut_one_is_rejected() {
    let m = Manifest {
        compiler: "velt 0.7.0 (abc)".into(),
        host: "h".into(),
        serves: needs(&["read"]),
        files: vec![("x".into(), "json/a.velt".into())],
    };
    let text = m.render();
    assert_eq!(Manifest::parse(&text), Some(m));
    assert_eq!(
        Manifest::parse(text.trim_end().strip_suffix(END).unwrap()),
        None
    );
    assert_eq!(
        Manifest::parse(&text.replace(HEADER, "velt shipped generator host 1")),
        None
    );
}

#[test]
fn a_host_written_is_found_with_its_std_files_as_inputs() {
    let (_tmp, std_root, dir) = shipped();
    assert!(dir.ends_with(source_key(SOURCE)));
    let (exe, files) = found(&dir, &std_root, &host_compiler_line()).unwrap();
    assert_eq!(exe, dir.join(EXE));
    assert_eq!(files.len(), 2, "{files:?}");
    assert!(files.iter().all(|f| f.starts_with("file ")));
    let manifest = std::fs::read_to_string(dir.join("manifest")).unwrap();
    assert!(manifest.contains(" json/generate.velt\n"), "{manifest}");
    assert!(
        !manifest.contains(&*std_root.to_string_lossy()),
        "{manifest}"
    );
}

#[test]
fn an_edited_std_file_another_compiler_or_changed_host_bytes_find_nothing() {
    let (_tmp, std_root, dir) = shipped();
    let compiler = host_compiler_line();
    assert!(found(&dir, &std_root, "velt 0.0.0 (other)").is_none());
    std::fs::write(dir.join(EXE), b"other bytes").unwrap();
    assert!(found(&dir, &std_root, &compiler).is_none());
    std::fs::write(dir.join(EXE), b"host bytes").unwrap();
    assert!(found(&dir, &std_root, &compiler).is_some());
    std::fs::write(std_root.join("generate.velt"), "export function b2() {}\n").unwrap();
    assert!(found(&dir, &std_root, &compiler).is_none());
}

/// A program runs it when it serves every generator the program needs, those of a program's own
/// (whose key is no std module's) included.
#[test]
fn a_host_is_found_for_the_generators_it_serves() {
    let (_tmp, std_root, dir) = shipped();
    let find = |needs: &[(String, String)]| {
        let compiler = host_compiler_line();
        find_in(&Check::new(None), &dir, needs, &std_root, &compiler).is_some()
    };
    assert!(find(&needs(&["write"])) && find(&needs(&["write", "read"])));
    assert!(!find(&needs(&["read", "other"])));
    assert!(!find(&[("velt/lang/equal/generate".into(), "read".into())]));
    assert!(!find(&[("g0".into(), "read".into())]));
}

/// A file's hash is remembered for the process (`std_cache::shipped::hash_of`), but by its size and time
/// too: an edit that keeps the size is seen.
#[test]
fn an_edit_of_the_same_size_is_seen_after_a_find() {
    let (_tmp, std_root, dir) = shipped();
    let compiler = host_compiler_line();
    assert!(found(&dir, &std_root, &compiler).is_some());
    let path = std_root.join("json").join("generate.velt");
    std::fs::write(&path, "export function z() {}\n").unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(later).unwrap();
    assert!(found(&dir, &std_root, &compiler).is_none());
}

#[test]
fn only_an_installed_velt_finds_shipped_hosts() {
    let tmp = tempfile::tempdir().unwrap();
    let prefix = tmp.path();
    let dir = prefix
        .join("lib/generate-host")
        .join(velt_codegen_llvm::host_triple());
    std::fs::create_dir_all(&dir).unwrap();
    let exe = prefix.join("bin").join("velt");
    assert_eq!(dir_of(&exe, &prefix.join("std")), Some(dir));
    assert_eq!(dir_of(&exe, &tmp.path().join("other/std")), None);
    assert_eq!(
        dir_of(&prefix.join("target/velt"), &prefix.join("std")),
        None
    );
}
