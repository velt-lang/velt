//! Publishing a version whose callers pass new kinds of arguments (#7979).
use super::{vir, DevSession, FxHashSet};

impl DevSession {
    /// New code at these keys accepts arguments its previous callers didn't pass.
    /// Keep a key until its slot changes: a build may fail or omit the function,
    /// leaving the old slot in place for a later save that brings the name back.
    pub fn widening<'a>(&mut self, keys: impl Iterator<Item = &'a str>) {
        self.widening.extend(
            keys.filter(|k| self.slots.contains_key(*k))
                .map(str::to_owned),
        );
    }
}

/// A widened function may itself make calls with new arguments. For two such
/// functions there need not be a safe order. A new module descriptor also has
/// its own order, which a caller using the new block must respect.
pub(super) fn conflict(
    widening: &FxHashSet<String>,
    keys: &[String],
    new_descriptor: bool,
) -> Option<String> {
    if widening.is_empty() {
        return None;
    }
    let mut changed = keys.iter().filter(|k| widening.contains(*k));
    changed.next()?;
    if new_descriptor {
        return Some("the new calls and the module initializers must change together".into());
    }
    changed
        .next()
        .map(|_| "the new calls need more than one function in place first".into())
}

/// No old code calls a new key. Fill those empty slots first, then the one
/// widened entry point, then the callers which can now use it.
pub(super) fn before_callers(
    order: &mut [usize],
    trampolines: &[Option<usize>],
    widening: &FxHashSet<String>,
    program: &vir::Program,
    define: &FxHashSet<&str>,
) {
    if widening.is_empty() {
        return;
    }
    let old = order.partition_point(|&i| trampolines[i].is_some());
    if let Some(at) = order[old..].iter().position(|&i| {
        let key = &program.funcs[i].symbol;
        widening.contains(key) && define.contains(key.as_str())
    }) {
        order[old..=old + at].rotate_right(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_slots_then_the_widened_entry_then_its_callers() {
        let names = ["caller", "new", "wider", "added"];
        let mut program = vir::Program::default();
        for key in names {
            program.funcs.push(vir::Function::new(
                key.into(),
                vec![],
                vir::Ty::Unit,
                vir::Linkage::Internal,
            ));
        }
        let trampolines = [None, Some(1), None, Some(3)];
        let mut order = super::super::store_order(&trampolines, &[]);
        let widening = ["wider".to_string()].into_iter().collect();
        let keys = names.map(str::to_string);
        assert!(conflict(&widening, &keys, false).is_none());
        before_callers(
            &mut order,
            &trampolines,
            &widening,
            &program,
            &names.into_iter().collect(),
        );
        assert_eq!(order, [1, 3, 2, 0]);
    }

    #[test]
    fn two_widened_bodies_or_a_new_descriptor_need_a_restart() {
        let keys = ["first", "second"].map(str::to_string);
        let widening = keys.iter().cloned().collect();
        assert!(conflict(&widening, &keys, false).is_some());
        assert!(conflict(&widening, &keys[..1], true).is_some());
        assert!(conflict(&widening, &["other".into()], true).is_none());
    }
}
