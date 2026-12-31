//! A save that changes values alone lowers the functions again that hold one (lower/edited.rs), but for a build that
//! says where values are made (boxing/cycles_sites.rs): that is of every function of the file.

use super::*;

const SRC: &str = "class Row { name = \"\"; }
function edited(): Row {
  const row = new Row();
  row.name = \"text\";
  return row;
}
function other(n: number): number[] {
  const all = [n, n + 1];
  return n > 1 ? all : [];
}
console.log(edited().name, other(2).length);
";

/// The program's own functions among those a save of another text in `edited` lowers again.
fn again(cycle_sites: bool) -> Vec<String> {
    let (before, sm) = std_src::check_src_map(SRC, None);
    let (after, now) = std_src::check_src_map(&SRC.replace("\"text\"", "\"a text\""), None);
    let opts = |sm| crate::LowerOptions {
        source_map: Some(sm),
        cycle_sites,
        ..Default::default()
    };
    let own = |d: &hir::Def| matches!(d, hir::Def::Fn(f) if f.name.ends_with("edited"));
    let (def, file) = (after.defs.iter().enumerate())
        .find_map(|(i, d)| match d {
            hir::Def::Fn(f) if own(d) => Some((hir::DefId(i as u32), f.span.file)),
            _ => None,
        })
        .expect("the program's own function");
    let Ok((_, _, kept)) = crate::KeptLowering::lower(Box::new(before), &opts(&sm)) else {
        panic!("not lowered");
    };
    let spliced = kept.splice(Box::new(after), None, (&[file], Some(&[def])), &opts(&now));
    let (delta, _) = spliced.unwrap_or_else(|(why, _)| panic!("{why}"));
    let named = delta.funcs.iter().map(|(_, f)| f.symbol.clone());
    named
        .filter(|s| ["edited", "other"].iter().any(|n| s.contains(n)))
        .collect()
}

#[test]
fn where_values_are_made_is_said_of_functions_that_hold_no_other_value() {
    assert_eq!(again(false).len(), 1, "{:?}", again(false));
    assert_eq!(again(true).len(), 2, "{:?}", again(true));
}
