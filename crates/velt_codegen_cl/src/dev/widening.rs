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

/// Which old slots must be filled before any other caller changes. The first
/// `defined` functions of the part have bodies. The others keep their old code.
pub(super) fn order(
    widening: &FxHashSet<String>,
    part: &vir::Program,
    defined: usize,
    new_descriptor: bool,
    has_slot: impl Fn(&str) -> bool,
) -> Result<Vec<usize>, String> {
    if widening.is_empty() {
        return Ok(vec![]);
    }
    let bodies = &part.funcs[..defined];
    let wider = |i: usize| i < defined && widening.contains(&bodies[i].symbol);
    let mut pending = (0..defined).filter(|&i| wider(i));
    let Some(first) = pending.next() else {
        return Ok(vec![]);
    };
    if new_descriptor {
        return Err("the new calls and the module initializers must change together".into());
    }
    if pending.next().is_none() {
        return Ok(vec![first]);
    }

    // During publication, an old slot that isn't widening still invokes old
    // code with its old calls. A new helper or a pinned body is already the
    // new code. Follow it, including addresses reached through static data.
    let mut edges = vec![vec![]; defined + part.statics.len()];
    for (i, f) in bodies.iter().enumerate() {
        if wider(i) || !has_slot(&f.symbol) {
            let calls = super::facts::references(f);
            edges[i].extend(
                calls
                    .into_iter()
                    .map(|(id, _)| id as usize)
                    .filter(|&j| j < defined),
            );
            edges[i].extend(
                super::facts::static_references(f)
                    .into_iter()
                    .map(|s| defined + s as usize),
            );
        }
    }
    for (i, data) in part.statics.iter().enumerate() {
        for (_, target) in &data.relocs {
            match target {
                vir::Const::Func(f) if (f.0 as usize) < defined => {
                    edges[defined + i].push(f.0 as usize)
                }
                vir::Const::Static(s) => edges[defined + i].push(defined + s.0 as usize),
                _ => {}
            }
        }
    }
    // A recursive call reaches the same new slot. Two different old slots
    // in the same component would each need the other to change first.
    let mut order = vec![];
    for group in velt_vir::scc::sccs(&edges) {
        let mut slots = group.into_iter().filter(|&i| wider(i));
        if let Some(i) = slots.next() {
            if slots.next().is_some() {
                return Err("the new calls need two functions in a cycle in place together".into());
            }
            order.push(i);
        }
    }
    Ok(order)
}

/// A store releases the ones before it. A running thread can enter a new
/// caller at once, so fill empty slots first (#880). Then either the widened
/// callees in dependency order or the new descriptor's init, drop and rest:
/// the first user of a new block initializes it once with the code those
/// slots hold, so the old initializers would lose the edit for good (#2811).
/// Keep this linear even when a save changes many functions at once.
pub(crate) fn store_order(trampolines: &[Option<usize>], priority: &[usize]) -> Vec<usize> {
    let mut order = Vec::with_capacity(trampolines.len());
    let mut placed = vec![false; trampolines.len()];
    for (i, t) in trampolines.iter().enumerate() {
        if t.is_some() {
            placed[i] = true;
            order.push(i);
        }
    }
    for &i in priority {
        if let Some(done) = placed.get_mut(i) {
            if !*done {
                *done = true;
                order.push(i);
            }
        }
    }
    order.extend((0..placed.len()).filter(|&i| !placed[i]));
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    use vir::{BasicBlock, BlockId, Callee, FuncId, Function, Linkage, Terminator, Ty};

    fn plan(calls: &[(usize, u32)], descriptor: bool) -> Result<Vec<usize>, String> {
        let mut p = vir::Program::default();
        for key in ["caller", "new", "outer", "inner"] {
            p.funcs.push(Function::new(
                key.into(),
                vec![],
                Ty::Unit,
                Linkage::Internal,
            ));
        }
        for &(from, to) in calls {
            p.funcs[from].blocks.push(BasicBlock {
                stmts: vec![],
                term: Terminator::Call {
                    callee: Callee::Func(FuncId(to)),
                    args: vec![],
                    dest: None,
                    next: BlockId(0),
                    unwind: None,
                },
            });
        }
        let widening = ["inner".to_string(), "outer".to_string()]
            .into_iter()
            .collect();
        let first = order(&widening, &p, 4, descriptor, |key| key != "new")?;
        Ok(super::super::store_order(
            &[None, Some(1), None, None],
            &first,
        ))
    }

    #[test]
    fn new_slots_then_widened_callees_then_callers() {
        for calls in [vec![(2, 3)], vec![(2, 1), (1, 3)], vec![(2, 3), (3, 3)]] {
            assert_eq!(plan(&calls, false).unwrap(), [1, 3, 2, 0]);
        }
        // A path through an unchanged slot still calls the old way.
        assert_eq!(
            plan(&[(2, 3), (3, 0), (0, 2)], false).unwrap(),
            [1, 3, 2, 0]
        );
    }

    #[test]
    fn two_widened_slots_in_a_cycle_or_a_new_descriptor_need_a_restart() {
        assert!(plan(&[(2, 3), (3, 2)], false).is_err());
        assert!(plan(&[(2, 1), (1, 3), (3, 2)], false).is_err());
        assert!(plan(&[], true).is_err());
    }
}
