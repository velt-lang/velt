//! A write of one field of an array header held in a local (`xs.1 = l + 1`, a `push` inlined):
//! the field's term takes the value written, and when that is the field plus a constant (an
//! append's new length), what was known of the field is known shifted by the constant. An array
//! header's length and capacity never wrap: they count elements whose memory was allocated, far
//! below 2^63, so `t + c` is the mathematical sum.

use velt_vir::vir::{Operand, Place, Proj, Rvalue, Ty};

use super::domain::{kill, State, Val};
use super::transfer::{copy_term, eval, Cx};

/// The most a field is shifted by in one write (an append adds one element; a `push` of several
/// adds a few).
const MAX_SHIFT: i128 = 1 << 32;

/// Applies the write `place = rv` of a field of a local to `st`; whether it was such a write (a
/// single field), so that the local's other fields stay what they were.
pub(super) fn written(cx: &Cx, st: &mut State, place: &Place, rv: &Rvalue) -> bool {
    if !matches!(place.proj.as_slice(), [Proj::Field(_)]) {
        return false;
    }
    let Some(t) = cx.place_term(place) else {
        // Not a field the analysis names: nothing it knows changes.
        return true;
    };
    match eval(cx, st, rv, Ty::U64) {
        Some(Val {
            base: Some(b),
            lo: c,
            hi,
        }) if b == t && c == hi && (0..=MAX_SHIFT).contains(&c) => shift(st, t, c),
        new => {
            kill(st, t);
            match rv {
                Rvalue::Use(Operand::Copy(s)) if s.proj.is_empty() && cx.tracks(s.local.0) => {
                    copy_term(st, s.local.0, t);
                }
                _ => {
                    if let Some(x) = new.filter(|x| x.base != Some(t)) {
                        st.vals.insert(t, x);
                    }
                }
            }
        }
    }
    true
}

/// `t` becomes `t + c`: facts bounding it from below gain `c`, those it bounds lose it, and the
/// values based on it are `c` less above it.
fn shift(st: &mut State, t: u32, c: i128) {
    for f in &mut st.facts {
        if f.y == t && f.x != Some(t) {
            f.k += c;
        } else if f.x == Some(t) && f.y != t {
            f.k -= c;
        }
    }
    for x in st.vals.values_mut() {
        if x.base == Some(t) {
            x.lo -= c;
            x.hi -= c;
        }
    }
    if let Some(x) = st.vals.get_mut(&t) {
        x.lo += c;
        x.hi += c;
    }
    st.conds
        .retain(|k| !super::domain::mentions(&k.a, t) && !super::domain::mentions(&k.b, t));
}
