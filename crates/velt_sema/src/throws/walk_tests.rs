//! The heap walk ([`super::walk`]) finds what the recursive walk finds. A chain deep enough to
//! need it has only calls in it, so the goldens about errors are checked here with every walk
//! continuing on the heap from its first function's sources, and compared with the recursive
//! walk: the same diagnostics, through every kind of frame (dispatch groups, interface slots,
//! field initializers, the methods of object literals being checked, a recursion's hint).

use std::cell::Cell;
use std::path::Path;

use crate::script_locals::sema_tests::programs;
use crate::{CheckOptions, SEMA_STACK_BUDGET, SEMA_STACK_BYTES};

thread_local! {
    /// Continue every walk on the heap (`walk::on_heap`).
    pub(super) static HEAP: Cell<bool> = const { Cell::new(false) };
    /// How many frames of each [`Kind`] the heap walk pushed.
    static FRAMES: Cell<[u32; KINDS]> = const { Cell::new([0; KINDS]) };
    /// How many functions the late-found walks of the throw checks went through
    /// (`slots_found_late`, `Ctx::recursion_found_late`).
    static LATE: Cell<u64> = const { Cell::new(0) };
}

pub(super) fn count_late() {
    LATE.set(LATE.get() + 1);
}

const KINDS: usize = 6;

/// A kind of frame of the heap walk.
#[derive(Clone, Copy, Debug)]
pub(super) enum Kind {
    Body,
    Recursion,
    Group,
    Slot,
    Inits,
    Provisional,
}

pub(super) fn count(k: Kind) {
    let mut n = FRAMES.get();
    n[k as usize] += 1;
    FRAMES.set(n);
}

/// The diagnostics of checking `src` (at `file`), with every walk on the heap when `heap`, and
/// how many frames of each kind the heap walk pushed.
fn diagnostics(file: &Path, src: &str, heap: bool) -> (Vec<String>, [u32; KINDS]) {
    let l = programs::load_src_lenient_at(file, src);
    let (modules, root) = (&l.modules, l.root);
    let run = || {
        HEAP.set(heap);
        FRAMES.set([0; KINDS]);
        let opts = CheckOptions::default();
        let (_, diags) =
            crate::check_on_current_thread(modules, root, opts, &[], None, None, SEMA_STACK_BUDGET);
        let shown: Vec<String> = diags.iter().map(|d| d.render(&l.sm)).collect();
        (shown, FRAMES.get())
    };
    std::thread::scope(|s| {
        let spawned = std::thread::Builder::new()
            .stack_size(SEMA_STACK_BYTES)
            .spawn_scoped(s, run);
        spawned.expect("sema thread").join().expect("sema thread")
    })
}

/// An object literal whose method calls, through a function, a method of the same literal: what
/// that throws comes from the literal's provisional slots while it is checked.
const PROVISIONAL: &str = "interface Steps {
  first(): number;
  second(): number;
}

function callFirst(s: Steps): number {
  return s.first();
}

function main() {
  const steps: Steps = {
    first(): number {
      if (Math.random() < 2) {
        throw new RangeError(\"first\");
      }
      return 1;
    },
    second(): number {
      try {
        return callFirst(this);
      } catch (e) {
        const n: number = e;
        return n;
      }
    },
  };
  console.log(steps.second());
}
";

/// The goldens about what functions throw.
fn about_errors(sub: &str, name: &str) -> bool {
    match sub {
        "errors" => ["throw", "catch", "reject"]
            .iter()
            .any(|w| name.contains(w)),
        _ => [
            "throws_",
            "object_literal_accessor_throws",
            "catch_types",
            "iface_method_write",
        ]
        .iter()
        .any(|w| name.starts_with(w)),
    }
}

#[test]
fn the_heap_walk_finds_what_the_recursive_walk_finds() {
    let dir = programs::repo_root().join("tests/golden/lang");
    let mut files = vec![];
    for sub in ["", "errors"] {
        let Ok(entries) = std::fs::read_dir(dir.join(sub)) else {
            continue;
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.ends_with(".velt") && about_errors(sub, &name) {
                files.push((e.path(), None));
            }
        }
    }
    files.sort();
    assert!(files.len() > 30, "{} goldens", files.len());
    files.push((dir.join("main.velt"), Some(PROVISIONAL)));
    let mut frames = [0; KINDS];
    for (f, inline) in &files {
        let src = match inline {
            Some(s) => s.to_string(),
            None => std::fs::read_to_string(f).expect("golden source"),
        };
        let (recursive, _) = diagnostics(f, &src, false);
        let (heap, pushed) = diagnostics(f, &src, true);
        assert_eq!(recursive, heap, "{}", f.display());
        for (all, n) in frames.iter_mut().zip(pushed) {
            *all += n;
        }
    }
    for (k, n) in frames.iter().enumerate() {
        assert!(
            *n > 0,
            "no frame of kind {k} in {} programs: {frames:?}",
            files.len()
        );
    }
}

/// The throw checks of a deep throwing chain walk the functions below them (to keep their
/// slots and hints for the next check) once between all of them: a few steps per function, not
/// one walk of the chain below per check (#4018; about 50 million steps here, and minutes).
#[test]
fn the_late_found_walks_of_a_deep_chain_take_linear_steps() {
    let n = 10_000;
    let mut src = String::new();
    for i in 0..n {
        let next = i + 1;
        src.push_str(&format!(
            "async function f{i}(): Promise<number> {{ return (await f{next}()) + 1; }}\n"
        ));
    }
    src.push_str(&format!(
        "async function f{n}(): Promise<number> {{ if (Math.random() < 2) {{ throw new RangeError(\"deep\"); }} return 0; }}\n\
         async function top(): Promise<number> throws TypeError {{ return await f0(); }}\n\
         function main() {{}}\n"
    ));
    let file = programs::repo_root().join("tests/inline/main.velt");
    let l = programs::load_src_lenient_at(&file, &src);
    let (modules, root) = (&l.modules, l.root);
    let run = || {
        LATE.set(0);
        let (_, diags) = crate::check_on_current_thread(
            modules,
            root,
            CheckOptions::default(),
            &[],
            None,
            None,
            SEMA_STACK_BUDGET,
        );
        let shown: Vec<String> = diags.iter().map(|d| d.message.clone()).collect();
        (shown, LATE.get())
    };
    let (shown, steps) = std::thread::scope(|s| {
        let spawned = std::thread::Builder::new()
            .stack_size(SEMA_STACK_BYTES)
            .spawn_scoped(s, run);
        spawned.expect("sema thread").join().expect("sema thread")
    });
    assert!(
        shown
            .iter()
            .any(|m| m
                .contains("`top` throws `RangeError`, which its `throws` clause does not allow")),
        "{shown:?}"
    );
    // Both walks, in each check of the program (it is checked again for the hints).
    assert!(steps > n as u64, "{steps} steps: the walks did not run");
    assert!(steps < 20 * n as u64, "{steps} steps for {n} functions");
}
