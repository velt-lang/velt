//! In a kept check's reload the passes after the modes write only the definitions they change
//! (`kept_checks::Kept::other` hashes each one written, and one written is copied first). The counts are the
//! process's (`velt_sema::check_work`), so this file has one test.

mod common;

use common::programs::load_src;
use velt_sema::generated::GenInput;
use velt_sema::{check_generating_kept, CheckOptions, KeptCheck};

/// Functions that throw nothing and keep all they have. Beside them one tests a type parameter's value for a
/// promise, which no instance here holds: that test is taken out again (`throws::held_params`).
fn program(functions: usize) -> String {
    let many: String = (0..functions)
        .map(|i| {
            format!(
                "function f{i}(n: number): number {{
                   const twice = n * 2;
                   return twice + {i};
                 }}
                 "
            )
        })
        .collect();
    let calls: String = (0..functions).map(|i| format!("f{i}(1) + ")).collect();
    format!(
        "{many}
         async function there<T>(work: () => T): Promise<T> {{ return work(); }}
         class Box {{ constructor(readonly held: number) {{}} }}
         function edited(n: number): number {{ return n + 1;           }}
         async function main() {{
           console.log(edited(2), new Box(1).held, {calls}0);
           console.log(await there(() => 3));
         }}"
    )
}

fn kept(src: &str) -> KeptCheck {
    let l = load_src(src);
    let modules = l.modules;
    let (opts, input) = (CheckOptions::default(), GenInput::default());
    let ((_, diags), pending) =
        check_generating_kept(&modules, l.root, opts, &input, &[], None, None);
    let pending = pending.unwrap_or_else(|| panic!("a kept check: {diags:?}"));
    // SAFETY: `modules` is the vector the check was given, alive and unchanged since.
    let kept = unsafe { pending.adopt(modules, vec![], None) };
    kept.ok().expect("the same modules")
}

#[test]
fn the_passes_of_a_reload_write_only_what_they_change() {
    let written = |functions: usize| {
        let src = program(functions);
        let kept = kept(&src);
        kept.prepare(&Default::default());
        // (An object made there: an edit that says nothing new goes through none of these passes, `kept_within`.
        // As long as what was there, so nothing after it moves.)
        let l = load_src(&src.replace("return n + 1;          ", "return new Box(n).held;"));
        let names = [("main".to_string(), "edited".to_string())];
        let before = velt_sema::check_work();
        let r = kept.reload(&l.modules, l.root, &names, (CheckOptions::default(), &[]));
        r.unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(kept.over_the_whole_program(), None);
        assert!(kept.not_within_its_functions().is_some());
        let now = velt_sema::check_work();
        (
            now.written_defs - before.written_defs,
            now.written_records - before.written_records,
        )
    };
    let (few, many) = (written(5), written(45));
    assert!(few.0 > 0, "the edited function at least");
    assert_eq!(few, many, "40 functions more, none of them changed");
}
