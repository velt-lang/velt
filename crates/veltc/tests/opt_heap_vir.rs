//! `tests/golden/lang/opt_heap_objects_aliases.velt` checks that every name of an object sees
//! every write; this checks that its objects really leave the heap in a release build, so the
//! golden exercises `heap_sroa`'s copies between names (#558) rather than heap objects.

use std::path::Path;

use veltc::cli::Emit;
use veltc::driver::{self, BuildOptions, Session};

/// The release VIR of a golden program.
fn release_vir(golden: &str) -> String {
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden")
        .join(golden);
    let opts = BuildOptions {
        input,
        release: true,
        emit: Emit::Vir,
        ..Default::default()
    };
    let mut sess = Session::new();
    match driver::compile(&mut sess, &opts) {
        Ok(program) => program.to_string(),
        Err(e) => panic!("{e:?}\n{}", sess.render_diagnostics()),
    }
}

/// The number of allocations in each function of `vir` that allocates, by function header: the
/// program's functions, not std's (`process.argv`, which the goldens read, is std code that
/// allocates its list), nor the allocator wrappers velt_opt adds (`velt.heap.alloc`,
/// `velt.heap.realloc`: their one call is the allocation of each caller of theirs, counted there).
fn allocations(vir: &str) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    let mut current = String::new();
    let mut std_fn = false;
    for line in vir.lines() {
        if line.starts_with("fn#") {
            current = line.to_string();
            std_fn = line.contains(" _V3std") || line.contains(" velt.heap.");
        } else if std_fn {
            continue;
        } else if (line.contains("= call extern#") && line.contains(" velt_heap_alloc("))
            // A release build's allocation of a known size, through std's hook (#2196).
            || (line.contains("= call fn#") && line.contains("P4heapN9heapAlloc"))
            // One that can fail (a run-time size, or a constant above 1 MiB), through the
            // allocator wrapper (velt_opt `heap_calls`).
            || (line.contains("= call fn#") && line.contains(" velt.heap.alloc("))
        {
            match out.last_mut() {
                Some((f, n)) if *f == current => *n += 1,
                _ => out.push((current.clone(), 1)),
            }
        }
    }
    out
}

#[test]
fn objects_under_several_names_leave_the_heap() {
    let vir = release_vir("lang/opt_heap_objects_aliases.velt");
    // `built`, `accumulated` and `renamed` (inlined into `main` or not) allocate nothing: their
    // objects are written through one name and read through another. Only `partial`'s two
    // objects stay, because `q` holds `a` on one path only.
    let allocs = allocations(&vir);
    let partial = allocs.iter().filter(|(f, _)| f.contains("partial"));
    assert_eq!(
        partial.map(|(_, n)| n).sum::<usize>(),
        2,
        "{allocs:?}\n{vir}"
    );
    assert_eq!(allocs.len(), 1, "{allocs:?}\n{vir}");
}

#[test]
fn objects_with_counted_fields_leave_the_heap() {
    let vir = release_vir("lang/opt_heap_counted_field_loop.velt");
    // The loop's `Holder` has a counted field (`res`): its drop reads the field through a copy,
    // so the object's address doesn't escape and the holder never reaches the heap. The one
    // allocation left is the shared `Res`, made once outside the loop. Passing the field's
    // address to the drop glue (as before) leaves a second allocation, the holder's, in the
    // loop.
    let allocs = allocations(&vir);
    assert_eq!(
        allocs.iter().map(|(_, n)| n).sum::<usize>(),
        1,
        "{allocs:?}\n{vir}"
    );
}
