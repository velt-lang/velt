//! `new Array<T>(n).fill(v)` (std's `arrayFilled`) of plain elements: the length is set once and
//! each element stored, with no `push` (a capacity test and a store of the length per element,
//! which the backend cannot make a `memset` or vector stores). Elements that are dropped are
//! still shared one by one.
//!
//! The check: in the release VIR of a program whose only array is such a one, no function grows
//! an array in a loop for `i32`, `u8` and a struct of numbers; for `string` one does.

mod no_window;
mod test_dir;

fn release_vir(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--release", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The functions of the program's own code and of `arrayFilled`'s instances that grow an array
/// in the loop that stores its elements: a block calling `_Garray_grow` or the `realloc` it is
/// inlined to lies on a cycle with a store through a pointer. (A length set once grows the array
/// in front of the stores, in a loop of its own that stores nothing.)
fn growing(vir: &str) -> Vec<String> {
    let mut found = vec![];
    for f in vir.split("\nfn#").skip(1) {
        let head = f.lines().next().unwrap_or_default();
        let body = f.split("\n}").next().unwrap_or_default();
        let ours = ["velt_main", "_V4main", "_V4make", "arrayFilled"];
        if ours.iter().any(|o| head.contains(o)) && grows_in_a_loop(body) {
            found.push(head.to_string());
        }
    }
    found
}

/// Whether a block of `body` (a function's VIR text) that grows an array is on a cycle with a
/// block that stores through a pointer (`(*p as T) = v`).
fn grows_in_a_loop(body: &str) -> bool {
    use std::collections::{HashMap, HashSet};
    // Each block's label, successors (every `bbN` after its label), whether it grows and
    // whether it stores.
    let mut blocks: HashMap<&str, (Vec<&str>, bool, bool)> = HashMap::new();
    let mut current = None;
    for line in body.lines() {
        let t = line.trim();
        if let Some(label) = t.strip_suffix(':').filter(|l| l.starts_with("bb")) {
            current = Some(label);
            blocks.entry(label).or_default();
            continue;
        }
        let Some(label) = current else { continue };
        let entry = blocks.entry(label).or_default();
        // The runtime's growth, or std's hook through its wrapper (velt_opt's heap_calls).
        entry.1 |= t.contains("_Garray_grow(")
            || t.contains("velt_heap_realloc(")
            || t.contains("velt.heap.realloc(");
        entry.2 |= t.starts_with("(*");
        for word in t.split(|c: char| !c.is_ascii_alphanumeric()) {
            if word.len() > 2
                && word.starts_with("bb")
                && word[2..].bytes().all(|b| b.is_ascii_digit())
            {
                entry.0.push(word);
            }
        }
    }
    // The blocks reachable from `start`, following `next`.
    let reach = |start: &str, next: &dyn Fn(&str) -> Vec<String>| {
        let mut seen = HashSet::new();
        let mut work = next(start);
        while let Some(b) = work.pop() {
            if seen.insert(b.clone()) {
                work.extend(next(&b));
            }
        }
        seen
    };
    let succs = |b: &str| -> Vec<String> {
        let e = blocks.get(b);
        e.map(|e| e.0.iter().map(|s| s.to_string()).collect())
            .unwrap_or_default()
    };
    let preds = |b: &str| -> Vec<String> {
        (blocks.iter())
            .filter(|(_, e)| e.0.contains(&b))
            .map(|(l, _)| l.to_string())
            .collect()
    };
    blocks.iter().filter(|(_, e)| e.1).any(|(label, _)| {
        let (from, to) = (reach(label, &succs), reach(label, &preds));
        // The blocks on a cycle through `label`.
        from.intersection(&to)
            .any(|b| blocks.get(b.as_str()).is_some_and(|e| e.2))
    })
}

fn program(elem: &str, value: &str) -> String {
    format!(
        "struct P {{ x: f64; y: f64; }}
function make(n: number, v: {elem}): {elem}[] {{
  return new Array<{elem}>(n).fill(v);
}}
const xs = make(process.argv.length * 7, {value});
console.log(xs.length);
"
    )
}

#[test]
fn plain_elements_are_stored_without_a_push() {
    for (elem, value) in [("i32", "3"), ("u8", "0"), ("P", "{ x: 1, y: 2 }")] {
        let vir = release_vir(&program(elem, value));
        assert!(vir.contains("velt_main"), "{elem}: the program's code");
        assert_eq!(growing(&vir), Vec::<String>::new(), "{elem}");
    }
}

#[test]
fn elements_that_are_dropped_are_pushed() {
    let vir = release_vir(&program(
        "string",
        "\"a string on the heap, of 24 bytes or more\"",
    ));
    assert!(!growing(&vir).is_empty());
}
