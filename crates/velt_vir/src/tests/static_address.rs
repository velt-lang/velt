//! Which statics may have copies (`StaticData::address_free`): a string's text may; one whose
//! address the program compares may not, whatever bytes it holds.

use super::statics_table::lower_source;

/// A symbol is the address of its record. One without a description is plain bytes, and with a
/// copy of it in each codegen unit `S === S` was false, and a map lost its entry, where two units
/// used `S`.
#[test]
fn the_record_of_a_symbol_without_a_description_has_one_copy() {
    let v = lower_source(
        "const S = Symbol();
const T = Symbol();

         function main() {
  const seen = new Map<symbol, string>([[S, \"some text\"]]);
           console.log(seen.get(T) ?? seen.get(S));
}
",
        false,
        false,
    );
    // `{ desc: VeltStr, key: u64 }`, all zero but the key (lower/symbols.rs).
    let records: Vec<_> = (v.statics.iter())
        .filter(|s| s.bytes.len() == 32 && s.relocs.is_empty() && s.bytes[..24] == [0; 24])
        .collect();
    assert_eq!(records.len(), 2, "{v}");
    assert!(records.iter().all(|s| !s.address_free), "{v}");
    let text = v.statics.iter().find(|s| s.bytes == b"some text");
    assert!(text.is_some_and(|s| s.address_free), "{v}");
}
