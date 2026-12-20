//! Evaluating every part of a concatenation before any is written: for a builder sized from
//! the parts' values (`build_sized`) and for an append that pushes the parts onto its target
//! (append.rs).

use velt_sema::hir::TyKind;

use super::{is_call, Part};
use crate::lower::sequence::{root_local, Later};
use crate::lower::{DropEntry, FnLower};
use crate::vir::{Operand, Place};

impl FnLower<'_, '_> {
    /// Can every part be evaluated before any is written ([`eval_parts`](Self::eval_parts)):
    /// does every string part finish (`fail()` has no string), and is every formatted part a
    /// number or a boolean (a copy, so it can be formatted after the parts after it ran)?
    pub(in crate::lower) fn evaluable_first(&mut self, parts: &[Part]) -> bool {
        parts.iter().all(|p| match p {
            Part::Text(_) => true,
            Part::Str(e) => {
                let t = self.sub(e.ty);
                !matches!(self.cx.kind(t), TyKind::Never)
            }
            Part::Format(e, _) => {
                let t = self.sub(e.ty);
                matches!(
                    self.cx.kind(t),
                    TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool
                )
            }
        })
    }

    /// Evaluate every part of `parts` ([`evaluable_first`](Self::evaluable_first)) in order,
    /// each held against what the parts after it may do: their values, for
    /// [`push_part`](Self::push_part) (`None` for static text). A part that throws leaves
    /// nothing written anywhere.
    pub(in crate::lower) fn eval_parts(&mut self, parts: &[Part]) -> Vec<Option<Operand>> {
        let mut later = vec![Later::default(); parts.len()];
        let mut acc = Later::default();
        for (i, p) in parts.iter().enumerate().rev() {
            later[i] = acc;
            if let Part::Str(e) | Part::Format(e, _) = p {
                let l = self.later_of(e);
                acc.locals |= l.locals;
                acc.memory |= l.memory;
            }
        }
        // A string part is read only when the builder is filled, after every later part ran: if
        // a later part may move the variable it reads (`${s}|${take(s)}`, which frees `s`), it is
        // held as if that part wrote the variable.
        for i in 0..parts.len() {
            let Part::Str(e) = &parts[i] else { continue };
            let Some(root) = root_local(e) else { continue };
            let moved = parts[i + 1..].iter().any(|p| match p {
                Part::Str(x) | Part::Format(x, _) => self.may_move_local(x, root),
                Part::Text(_) => false,
            });
            later[i].locals |= moved;
        }
        let mut values = Vec::with_capacity(parts.len());
        for (i, p) in parts.iter().enumerate() {
            values.push(match p {
                Part::Text(_) => None,
                Part::Str(e) if is_call(e) => {
                    let before = self.temps_now();
                    let v = self.expr_held(e, later[i]);
                    self.drop_arguments(&before, &v);
                    Some(v)
                }
                Part::Format(e, _) => match self.formatted_input(e) {
                    Some(copy) => Some(copy),
                    None => Some(self.expr_held(e, later[i])),
                },
                Part::Str(e) => Some(self.expr_held(e, later[i])),
            });
        }
        values
    }

    /// After a fresh part's call (`before`: the temporaries owned before it, its value `v`): drop
    /// the call's argument temporaries now rather than at the end of the statement. The call
    /// has returned and nothing reads them any more; a string the result shares with one of
    /// them (`renderToStringSync(page())` returns the page element's markup) is then the
    /// result's alone, so the template can reuse its buffer.
    fn drop_arguments(&mut self, before: &[Place], v: &Operand) {
        let Operand::Copy(keep) = v else { return };
        if !keep.proj.is_empty() || self.dead() {
            return;
        }
        let Some(scope) = self.scopes.last_mut() else {
            return;
        };
        let mut done = vec![];
        let mut i = 0;
        while i < scope.drops.len() {
            match &scope.drops[i] {
                DropEntry::Temp(t, _) if t != keep && !before.contains(t) => {
                    done.push(scope.drops.remove(i))
                }
                _ => i += 1,
            }
        }
        for d in &done {
            self.drop_entry(d);
        }
    }

    /// The temporaries the innermost scope owns now (see `drop_arguments`).
    fn temps_now(&self) -> Vec<Place> {
        let Some(scope) = self.scopes.last() else {
            return vec![];
        };
        scope
            .drops
            .iter()
            .filter_map(|d| match d {
                DropEntry::Temp(t, _) => Some(t.clone()),
                _ => None,
            })
            .collect()
    }
}
