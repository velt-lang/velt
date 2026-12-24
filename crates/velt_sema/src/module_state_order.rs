//! In which order the program's modules are evaluated ([`module_order`]).

use rustc_hash::FxHashMap;

use super::module_imports;
use crate::ctx::Ctx;

/// Module indices in evaluation order; per module, whether the root's walk reached it (whether
/// Node evaluates it); and whether any import reaches it.
///
/// First those reachable from the root by a post-order walk over value imports, the root last of
/// them. Std's modules that no import reaches, and those imported for their types alone, go before
/// the root, which may use what they hold. Then come the modules that the root doesn't reach
/// (`velt check` of a package holds all of them, #6346): each after the modules it imports, the
/// root among them, as when something imports it. `reads_of(m)`: the modules whose state `m`'s
/// initializers always read, which says where a circle of these is entered.
pub(super) fn module_order(
    cx: &Ctx,
    reads_of: &dyn Fn(usize) -> Vec<usize>,
) -> (Vec<usize>, Vec<bool>, Vec<bool>) {
    let n = cx.modules.len();
    let by_path: FxHashMap<&str, usize> = (cx.modules.iter().enumerate())
        .map(|(i, m)| (m.path.as_str(), i))
        .collect();
    let mut walk = Walk {
        find: &|m| {
            (module_imports(cx, m).into_iter())
                .filter_map(|(_, path, evaluates)| Some((*by_path.get(path)?, evaluates)))
                .collect()
        },
        imports: vec![None; n],
        seen: vec![false; n],
        out: Vec::new(),
    };
    walk.from(cx.root);
    let evaluated = walk.seen.clone();
    let root = walk.out.pop();
    let mut reached = vec![false; n];
    reached[cx.root] = true;
    let mut todo = vec![cx.root];
    while let Some(m) = todo.pop() {
        for &(dep, _) in walk.imports_of(m) {
            if !reached[dep] {
                reached[dep] = true;
                todo.push(dep);
            }
        }
    }
    for (m, module) in cx.modules.iter().enumerate() {
        if (module.is_std || reached[m]) && !walk.seen[m] {
            walk.seen[m] = true;
            walk.out.push(m);
        }
    }
    walk.out.extend(root);
    walk.rest(reads_of);
    (walk.out, evaluated, reached)
}

/// A circle of more modules than this is entered at its first one, whatever that reads.
const MAX_TRIED: usize = 64;

/// The walk of [`module_order`].
struct Walk<'a> {
    /// A module's imports: the module and whether the import evaluates it.
    find: &'a dyn Fn(usize) -> Vec<(usize, bool)>,
    /// `find`'s answers.
    imports: Vec<Option<Vec<(usize, bool)>>>,
    /// The modules in `out`, or about to be.
    seen: Vec<bool>,
    out: Vec<usize>,
}

impl Walk<'_> {
    fn imports_of(&mut self, m: usize) -> &[(usize, bool)] {
        self.imports[m].get_or_insert_with(|| (self.find)(m))
    }

    /// Adds `start` and what it imports for its values to `out`, each after its imports, but for
    /// what is there already.
    fn from(&mut self, start: usize) {
        if std::mem::replace(&mut self.seen[start], true) {
            return;
        }
        // Iterative post-order: (module, next import to visit).
        let mut stack = vec![(start, 0usize)];
        while let Some((m, next)) = stack.pop() {
            let Some(&(dep, evaluates)) = self.imports_of(m).get(next) else {
                self.out.push(m);
                continue;
            };
            stack.push((m, next + 1));
            if evaluates && !self.seen[dep] {
                self.seen[dep] = true;
                stack.push((dep, 0));
            }
        }
    }

    /// Adds the modules not in `out` yet. Where a circle is entered decides which of its modules
    /// runs first, so the modules that none of the others import go first: they are outside every
    /// circle. A circle left after them is entered where no module reads another too early, if
    /// there is such a place: whoever imports it has to enter it there.
    fn rest(&mut self, reads_of: &dyn Fn(usize) -> Vec<usize>) {
        let left: Vec<usize> = (0..self.seen.len()).filter(|&m| !self.seen[m]).collect();
        let mut imported = vec![false; self.seen.len()];
        for &m in &left {
            for &(dep, evaluates) in self.imports_of(m) {
                imported[dep] |= evaluates && dep != m;
            }
        }
        for &m in left.iter().filter(|&&m| !imported[m]) {
            self.from(m);
        }
        for m in left {
            if self.seen[m] {
                continue;
            }
            let (seen, start) = (self.seen.clone(), self.out.len());
            self.from(m);
            let first: Vec<usize> = self.out[start..].to_vec();
            if first.len() == 1 || first.len() > MAX_TRIED {
                continue;
            }
            let reads: FxHashMap<usize, Vec<usize>> =
                first.iter().map(|&of| (of, reads_of(of))).collect();
            let early = |order: &[usize]| {
                (order.iter().enumerate())
                    .any(|(i, of)| order[i + 1..].iter().any(|later| reads[of].contains(later)))
            };
            if !early(&first) {
                continue;
            }
            // Only from a module of `m`'s own circle are the same modules reached.
            let found = first.iter().find_map(|&other| {
                self.seen.clone_from(&seen);
                self.out.truncate(start);
                self.from(other);
                let order = self.out[start..].to_vec();
                (order.len() == first.len() && !early(&order)).then_some(order)
            });
            for &of in &first {
                self.seen[of] = true;
            }
            self.out.truncate(start);
            self.out.extend(found.unwrap_or(first));
        }
    }
}
