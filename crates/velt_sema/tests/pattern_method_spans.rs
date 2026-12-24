//! Methods taken out of one object pattern (`{ onMounted, onUnmounted }: Ctx`) are function values
//! made at their own keys (#6082). What such a value throws is kept from one check of the program
//! to the next by its position (`throws::fn_flows`): with that of the whole pattern, the errors of
//! one method went to the other, and a callback that throws was refused.

mod common;

use common::programs::load_src;
use velt_sema::hir;

#[test]
fn each_method_of_a_pattern_is_made_at_its_key() {
    let src = r#"
interface Ctx {
  onMounted(fn: (n: number) => void): void;
  onUnmounted(fn: (n: number) => void): void;
}
function setup({ onMounted, onUnmounted }: Ctx): void {
  onMounted((n) => console.log(n));
  onUnmounted((n) => console.log(n));
}
function local(ctx: Ctx): void {
  const { onMounted, onUnmounted: last = (): void => {} } = ctx;
  onMounted((n) => console.log(n));
  last((n) => console.log(n));
}
setup({ onMounted: (fn) => fn(1), onUnmounted: (fn) => fn(2) });
local({ onMounted: (fn) => fn(1), onUnmounted: (fn) => fn(2) });
"#;
    let loaded = load_src(src);
    let (program, diags) = loaded.check();
    let program = program.unwrap_or_else(|| panic!("{}", loaded.render(&diags)));
    let file = loaded.modules[loaded.root].file;
    let mut at: Vec<&str> = (program.defs.iter())
        .filter_map(|d| match d {
            hir::Def::Fn(f) if f.span.file == file && f.name.contains("{closure") => {
                Some(&src[f.span.lo as usize..f.span.hi as usize])
            }
            _ => None,
        })
        .filter(|text| !text.contains("=>"))
        .collect();
    at.sort_unstable();
    assert_eq!(at, ["onMounted", "onMounted", "onUnmounted", "onUnmounted"]);
}
