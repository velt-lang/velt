//! Call-site hints (`Function::inline_calls`, `hints.rs`) through inlining (#4381).

use super::*;

/// A hinting function (an inline `Promise.all`'s poll, calling its child twice) inlined into its
/// caller brings its hint with the calls it brings, and the check keeps the hint in both: every
/// function calling the child hints it.
#[test]
fn an_inlined_hinting_function_brings_its_hints_to_its_caller() {
    let mut pb = ProgramBuilder::new();
    let child = pb.add(adder("child", 500, Linkage::Internal));
    let mut parent = caller_named("parent", &[child], 2, Linkage::Internal);
    parent.inline_calls = vec![child];
    let parent = pb.add(parent);
    // `main` calls `parent` once (inlined there) and `outer` calls it twice, so `parent` stays.
    let main = pb.add(caller(&[parent], 1));
    let outer = pb.add(caller_named("outer", &[parent], 2, Linkage::Export));
    let mut p = pb.finish();
    inline(&mut p);
    let main_f = &p.funcs[main.0 as usize];
    assert_eq!(calls_to(main_f, parent), 0);
    assert_eq!(calls_to(main_f, child), 2);
    assert_eq!(main_f.inline_calls, [child]);
    super::super::hints::check(&mut p);
    for f in [parent, main, outer] {
        let calls = calls_to(&p.funcs[f.0 as usize], child) > 0;
        let hinted = p.funcs[f.0 as usize].inline_calls.contains(&child);
        assert_eq!(hinted, calls, "{}", p.funcs[f.0 as usize].symbol);
    }
}
