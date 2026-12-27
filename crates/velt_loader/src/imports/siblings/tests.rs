use super::{Job, MIN_FILES};
use crate::tests::{load, messages, paths, Tree};
use crate::LoadOptions;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::thread;
use vpm::probe;

#[derive(Clone, Copy, Default)]
pub(super) struct Hook {
    threads: Option<usize>,
    seed: usize,
    panic_off: Option<thread::ThreadId>,
}

thread_local! {
    static HOOK: Cell<Hook> = Cell::new(Hook::default());
    static COUNTS: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

pub(super) fn hook() -> Hook {
    HOOK.get()
}

pub(super) fn threads() -> Option<usize> {
    hook().threads
}

pub(super) fn spawned() {
    let (a, b) = COUNTS.get();
    COUNTS.set((a + 1, b));
}

pub(super) fn reparsed() {
    let (a, b) = COUNTS.get();
    COUNTS.set((a, b + 1));
}

impl Hook {
    pub(super) fn skip_caller(&self) -> bool {
        self.panic_off == Some(thread::current().id())
    }

    pub(super) fn before(&self, job: &Job<'_>) {
        if self.panic_off.is_some() && job.i == 0 {
            panic!("test parser panic");
        }
        let x = (job.i ^ self.seed).wrapping_mul(2654435761);
        for _ in 0..((x >> 12) & 31) {
            thread::yield_now();
        }
    }
}

fn program(tree: &Tree, files: usize) -> PathBuf {
    let mut imports = String::new();
    for i in 0..files {
        tree.write(
            &format!("f{i}.velt"),
            &format!("export const k{i} = {i};\n"),
        );
        imports.push_str(&format!("import {{ k{i} }} from \"./f{i}\";\n"));
    }
    tree.write("main.velt", &imports)
}

/// Include positions inside the trees, the order of diagnostics and the complete read set.
fn observed(root: &Path, opts: LoadOptions, threads: usize, seed: usize) -> (String, probe::Seen) {
    HOOK.set(Hook {
        threads: Some(threads),
        seed,
        panic_off: None,
    });
    COUNTS.set((0, 0));
    let ((loaded, diags, sm), seen) = probe::record(|| load(root, opts));
    let files: Vec<_> = sm.files().map(|(id, f)| (id, &f.path, f.text())).collect();
    let modules: Vec<_> = loaded
        .modules
        .iter()
        .map(|m| (m.file, &m.path, &m.imports, &m.ast))
        .collect();
    (format!("{files:?}\n{modules:?}\n{diags:?}"), seen)
}

#[test]
fn ordered_diagnostics_numbers_cycles_and_shared_paths() {
    let tree = Tree::new();
    let root = program(&tree, 2 * MIN_FILES);
    let mut src = std::fs::read_to_string(&root).unwrap();
    src.insert_str(
        src.find("import { k5 }").unwrap(),
        "import \"./missing\";\n",
    );
    src.push_str("import { k3 } from \"./sub/../f3\";\nimport \"./f4\";\n");
    tree.write("main.velt", &src);
    tree.write("f1.velt", "import \"./main\";\nexport const k1 = ;");
    tree.write("f9.velt", "import \"./f1\";\nexport const k9 = ;");
    tree.write("f12.velt", "import \"./f13\";\n");
    tree.write("f13.velt", "import \"./f12\";\n");
    let base = observed(&root, LoadOptions::default(), 1, 0);
    assert_eq!(COUNTS.get(), (0, 0));
    assert!(base.0.contains("cannot find module"));
    let (l, d, _) = load(&root, LoadOptions::default());
    assert_eq!(paths(&l).len(), 2 * MIN_FILES + 1);
    assert!(d.len() >= 3, "{:?}", messages(&d));
    for n in [2, 4, 8] {
        for seed in [11, 107] {
            let got = observed(&root, LoadOptions::default(), n, seed);
            assert_eq!(COUNTS.get(), (n - 1, 0));
            assert_eq!(got, base);
        }
    }
}

#[test]
fn a_later_edit_does_not_change_the_parse_or_its_stamp() {
    let tree = Tree::new();
    let src = "export const before = true;\n";
    let path = tree.write("source.velt", src);
    let ignored = tree.write("ignored.velt", "export const ignored = true;");
    let jobs = [
        Job {
            i: 0,
            file: velt_common::FileId(3),
            path: &path,
        },
        Job {
            i: 1,
            file: velt_common::FileId(4),
            path: &ignored,
        },
    ];
    let ((text, parsed), seen) = probe::record(|| {
        let results = super::read_all(&jobs, 2, None);
        tree.write("source.velt", "export const after = false;\n");
        let (_, chosen) = results.into_iter().find(|(i, _)| *i == 0).unwrap();
        chosen.take().unwrap()
    });
    assert_eq!(text, src);
    assert_eq!(seen.read.len(), 1);
    assert_eq!(
        seen.read.values().next().unwrap().hash,
        probe::content_hash(src.as_bytes())
    );
    assert!(format!("{:?}", parsed.unwrap().parsed.module).contains("before"));
}

#[test]
fn failed_read_does_not_consume_a_number() {
    let tree = Tree::new();
    let root = program(&tree, MIN_FILES + 2);
    std::fs::write(tree.path("f1.velt"), [0xff]).unwrap();
    let base = observed(&root, LoadOptions::default(), 1, 0);
    assert!(base.0.contains("cannot read module"));
    let got = observed(&root, LoadOptions::default(), 4, 17);
    assert_eq!(COUNTS.get(), (3, MIN_FILES));
    assert_eq!(got, base);
}

#[test]
fn only_a_test_imports_the_extra_module() {
    let tree = Tree::new();
    let root = program(&tree, MIN_FILES);
    let test = tree.write("test.velt", "import \"./only\";\n");
    tree.write("only.velt", "export const testOnly = true;\n");
    let roots = [test];
    let opts = || LoadOptions {
        extra_roots: &roots,
        ..Default::default()
    };
    let base = observed(&root, opts(), 1, 0);
    assert!(base.0.contains("testOnly"));
    assert_eq!(observed(&root, opts(), 4, 5), base);
    assert_eq!(COUNTS.get(), (3, 0));
    assert!(!observed(&root, LoadOptions::default(), 4, 5)
        .0
        .contains("testOnly"));
}

#[test]
fn small_groups_and_editor_overlays_stay_serial() {
    let tree = Tree::new();
    let root = program(&tree, MIN_FILES - 1);
    observed(&root, LoadOptions::default(), 8, 0);
    assert_eq!(COUNTS.get(), (0, 0));
    let root = program(&tree, MIN_FILES);
    let overlay = [(
        tree.path("f0.velt"),
        "export const unsaved = 1;".to_string(),
    )]
    .into();
    let opts = LoadOptions {
        overlay: Some(&overlay),
        ..Default::default()
    };
    assert!(observed(&root, opts, 8, 0).0.contains("unsaved"));
    assert_eq!(COUNTS.get(), (0, 0));
}

#[test]
fn panic_on_a_worker_reports_the_path_and_joins_the_group() {
    let tree = Tree::new();
    let root = program(&tree, MIN_FILES);
    HOOK.set(Hook {
        threads: Some(3),
        seed: 9,
        panic_off: Some(thread::current().id()),
    });
    let result = std::panic::catch_unwind(|| load(&root, LoadOptions::default()));
    let err = result.err().expect("the panic must reach the loader");
    let msg = err.downcast_ref::<String>().expect("a path in the panic");
    assert!(
        msg.contains("internal compiler error") && msg.contains("f0.velt"),
        "{msg}"
    );
    assert_eq!(
        observed(&root, LoadOptions::default(), 1, 0),
        observed(&root, LoadOptions::default(), 4, 0)
    );
}
