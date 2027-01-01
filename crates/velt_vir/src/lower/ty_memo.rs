//! An answer per type that is a type too ([`TyMemo`]), looked up once or more for nearly every
//! expression lowered (`Cx::canon`): a slot per id of the type table, not a hash map.

use velt_sema::hir::TyId;

/// No answer yet.
const NONE: TyId = TyId(u32::MAX);

/// A map from types to types.
#[derive(Default, Clone)]
pub(super) struct TyMemo(Vec<TyId>);

impl TyMemo {
    pub(super) fn get(&self, t: TyId) -> Option<TyId> {
        self.0.get(t.0 as usize).copied().filter(|&a| a != NONE)
    }

    pub(super) fn insert(&mut self, t: TyId, answer: TyId) {
        let at = t.0 as usize;
        if at >= self.0.len() {
            self.0.resize(at + 1, NONE);
        }
        self.0[at] = answer;
    }

    /// Without an answer for `t`, as if it had never had one.
    pub(super) fn forget(&mut self, t: TyId) {
        if let Some(answer) = self.0.get_mut(t.0 as usize) {
            *answer = NONE;
        }
    }

    /// Every answer of `other`, over those here.
    pub(super) fn insert_all(&mut self, other: TyMemo) {
        for (i, answer) in other.0.into_iter().enumerate() {
            if answer != NONE {
                self.insert(TyId(i as u32), answer);
            }
        }
    }

    /// [`insert`](Self::insert) unless `t` has an answer.
    pub(super) fn insert_new(&mut self, t: TyId, answer: TyId) {
        if self.get(t).is_none() {
            self.insert(t, answer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_kept_and_a_type_without_one_has_none() {
        let mut m = TyMemo::default();
        assert_eq!(m.get(TyId(3)), None);
        m.insert(TyId(3), TyId(7));
        assert_eq!(
            (m.get(TyId(3)), m.get(TyId(2)), m.get(TyId(4))),
            (Some(TyId(7)), None, None)
        );
        m.insert_new(TyId(3), TyId(9));
        m.insert_new(TyId(5), TyId(9));
        assert_eq!(
            (m.get(TyId(3)), m.get(TyId(5))),
            (Some(TyId(7)), Some(TyId(9)))
        );
    }
}
