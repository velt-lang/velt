//! The hashes a table is compared by.

use super::bytes_of;

#[test]
fn a_content_hash_is_read_as_its_bytes() {
    let hash = vpm::probe::content_hash(b"export const a = 1;\n");
    let bytes = bytes_of(&hash).expect("32 bytes");
    let spelled: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(spelled, hash);
}

/// What is no hash of 64 hexadecimal digits is none, so no module is taken for the table's.
#[test]
fn anything_else_is_no_hash() {
    for bad in ["", "ab", &"g".repeat(64), &"a".repeat(63), &"é".repeat(32)] {
        assert_eq!(bytes_of(bad), None, "{bad}");
    }
}
