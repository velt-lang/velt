//! A write of one field of an array header held in a local (`xs.1 = l + 1`, a `push` inlined):
//! the field's term takes the value written, and when that is the field plus a constant (an
//! append's new length), what was known of the field is known shifted by the constant. An array
//! header's length and capacity never wrap: they count elements whose memory was allocated, far
//! below 2^63, so `t + c` is the mathematical sum.

use velt_vir::vir::{BinOp, Const, Operand, Place, Proj, Rvalue, Ty};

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
    // The field plus a constant, by an equality (`l = xs.1; l2 = l + 1; xs.1 = l2`), when the
    // field's value is an interval and so the sum's is too.
    if let Some((s, c)) = eq_of(cx, st, rv) {
        if s == t && (0..=MAX_SHIFT).contains(&c) {
            shift(st, t, c);
            return true;
        }
    }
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

/// The term and the constant an unsigned `u64` rvalue is that term plus (modulo 2^64), by the
/// equalities of `st`: a read of a term, a copy of a local, a constant added to either.
pub(super) fn eq_of(cx: &Cx, st: &State, rv: &Rvalue) -> Option<(u32, i128)> {
    let of = |op: &Operand| -> Option<(u32, i128)> {
        let Operand::Copy(p) = op else { return None };
        if !p.proj.is_empty() {
            return cx.place_term(p).map(|t| (t, 0));
        }
        let ty = cx.func.locals.get(p.local.0 as usize)?.ty;
        (ty == Ty::U64).then_some(())?;
        (st.eqs.iter())
            .find(|e| e.0 == p.local.0)
            .map(|e| (e.1, e.2))
    };
    let constant = |op: &Operand| match op {
        Operand::Const(Const::Int(c), Ty::U64) => {
            Some(crate::constfold::normalize(c.get(), Ty::U64))
        }
        _ => None,
    };
    match rv {
        Rvalue::Use(op) => of(op),
        // A signed local as `u64` is its term (`Cx::signed_term`).
        Rvalue::Cast(Operand::Copy(p), Ty::U64)
            if p.proj.is_empty()
                && cx.tracks(p.local.0)
                && cx.func.locals[p.local.0 as usize].ty.is_signed() =>
        {
            Some((cx.signed_term(p.local.0), 0))
        }
        // A whole double as `u64` is its view (`whole`).
        Rvalue::Cast(Operand::Copy(p), Ty::U64)
            if p.proj.is_empty() && cx.tracks(p.local.0) && cx.is_whole(p.local.0) =>
        {
            Some((cx.pos_term(p.local.0), 0))
        }
        Rvalue::Binary(BinOp::Add, a, b) => {
            let ((t, c), k) = match (of(a), of(b)) {
                (Some(x), None) => (x, constant(b)?),
                (None, Some(x)) => (x, constant(a)?),
                _ => return None,
            };
            // Small offsets only, so that the sum stays one: an offset near 2^64 is a negative one.
            (k <= MAX_SHIFT).then_some((t, c + k))
        }
        _ => None,
    }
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
    for e in &mut st.eqs {
        if e.1 == t {
            e.2 -= c;
        }
    }
    st.conds
        .retain(|k| !super::domain::mentions(&k.a, t) && !super::domain::mentions(&k.b, t));
}
