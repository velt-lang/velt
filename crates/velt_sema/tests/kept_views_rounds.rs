//! A check that keeps itself for `velt dev` finds out about views as early as one that doesn't
//! (`view_refusal/early.rs`), and takes no round of its own for them. The number of rounds is the
//! process's (`velt_sema::check_rounds`): this file has one test.

mod common;

use common::programs::load_src;
use velt_sema::generated::GenInput;
use velt_sema::{check_generating, check_generating_kept, check_rounds, CheckOptions, Checked};

#[test]
fn a_kept_check_takes_no_round_for_its_views() {
    let l = load_src(
        "interface Named { name(): string }
         interface Tagged { tag?: string }
         const p: any = new Proxy({} as any, { get: () => 3 });
         const it: Named = { name(): string { return \"i\"; } };
         function main(): void {
           try { (it as unknown as Tagged).tag = \"t\"; } catch { }
           console.log(p.q);
         }",
    );
    let (opts, input) = (CheckOptions::default, GenInput::default());
    let before = check_rounds();
    let (out, diags) = check_generating(&l.modules, l.root, opts(), &input, &[], None, None);
    assert!(matches!(out, Some(Checked::Program(_))), "{diags:?}");
    let plain = check_rounds() - before;
    let ((out, diags), kept) =
        check_generating_kept(&l.modules, l.root, opts(), &input, &[], None, None);
    assert!(matches!(out, Some(Checked::Program(_))), "{diags:?}");
    assert!(kept.is_some());
    assert_eq!(check_rounds() - before - plain, plain);
}
