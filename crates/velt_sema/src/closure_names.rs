//! The numbers of closures over the versions of a program that `velt dev` runs. A closure is named
//! by its place among those of the function it is in (`main::{closure#1}`), so one written before it
//! gives it another number, and a value made before the edit would run another closure's code: the
//! program would have to restart. Each version after the first is renamed here, before it is lowered:
//! a closure the edit left alone keeps its number, an edited one takes the number of the one it was,
//! and a new one gets a number no version has used in that function.
//!
//! Everything but [`FnDef::name`] refers to a closure by its definition, so its name is all there is
//! to change.
//!
//! [`FnDef::name`]: crate::hir::FnDef::name

use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHasher};
use velt_common::{FileId, SourceMap};

use crate::hir::{Def, Program};

const MARK: &str = "::{closure#";

/// The closures of a version, by the function each is in directly.
#[derive(Clone, Debug, Default)]
pub struct ClosureNames(FxHashMap<String, Family>);

/// The closures of one function, in the order of the source.
#[derive(Clone, Debug, Default)]
struct Family {
    closures: Vec<Closure>,
    /// The first number no version has used.
    next: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Closure {
    number: u32,
    /// Where it starts in its file.
    at: u32,
    /// A hash of its source text.
    text: u64,
    /// A hash of what it captures: names and ways.
    captures: u64,
}

/// The function closure `name` is in directly, and its number there.
fn split(name: &str) -> Option<(&str, u32)> {
    let name = name.strip_suffix('}')?;
    let at = name.rfind(MARK)?;
    Some((&name[..at], name[at + MARK.len()..].parse().ok()?))
}

fn hash(x: impl Hash) -> u64 {
    let mut h = FxHasher::default();
    x.hash(&mut h);
    h.finish()
}

/// The closures of `p` in files that `takes`, each with its definition's number, by the name of the
/// function it is in.
fn closures(
    p: &Program,
    sm: &SourceMap,
    takes: impl Fn(FileId) -> bool,
) -> FxHashMap<String, Vec<(usize, Closure)>> {
    let mut found: FxHashMap<String, Vec<(usize, Closure)>> = FxHashMap::default();
    for (i, def) in p.defs.iter().enumerate() {
        let Def::Fn(f) = def else { continue };
        let Some((parent, number)) = split(&f.name).filter(|_| takes(f.span.file)) else {
            continue;
        };
        let text = sm.get(f.span.file).text();
        let captures: Vec<_> = (f.captures.iter())
            .map(|c| {
                let local = f.body.locals.get(c.inner.0 as usize);
                (local.map(|l| l.name.as_str()), format!("{:?}", c.mode))
            })
            .collect();
        let closure = Closure {
            number,
            at: f.span.lo,
            text: hash(text.get(f.span.lo as usize..f.span.hi as usize)),
            captures: hash(&captures),
        };
        let family = found.entry(parent.to_string()).or_default();
        family.push((i, closure));
    }
    for all in found.values_mut() {
        all.sort_unstable_by_key(|(i, c)| (c.at, c.number, *i));
    }
    found
}

/// Has each of the closures its own number? Two of one are not told apart by it ([`shared`]).
fn distinct(all: &[Closure]) -> bool {
    let mut seen = rustc_hash::FxHashSet::default();
    all.iter().all(|c| seen.insert(c.number))
}

impl ClosureNames {
    /// Those of `p`, the version after this one, whose edit changed literals of `files` alone and
    /// left every closure the name of the one in its place. `None`: a closure is another one's by
    /// its text (two that differ in a literal changed places), so its name isn't its own.
    pub fn with_literals(
        &self,
        p: &Program,
        sm: &SourceMap,
        files: &[FileId],
    ) -> Option<ClosureNames> {
        let mut now = self.clone();
        for (parent, all) in closures(p, sm, |f| files.contains(&f)) {
            let family = now.0.get_mut(&parent)?;
            let all: Vec<Closure> = all.into_iter().map(|(_, c)| c).collect();
            let mut next = family.next;
            let numbers = numbers(&family.closures, &all, &mut next);
            if distinct(&all) && !numbers.iter().eq(all.iter().map(|c| &c.number)) {
                return None;
            }
            family.closures = all;
        }
        Some(now)
    }

    /// Renames the closures of `p`, the version after this one, as the module docs say. Its names
    /// are those then.
    pub fn renumber(&self, p: &mut Program, sm: &SourceMap) -> ClosureNames {
        let mut now = self.clone();
        // Outer closures first: the ones in them start with their names.
        let mut families: Vec<_> = closures(p, sm, |_| true).into_iter().collect();
        families.sort_unstable_by_key(|(parent, _)| (parent.matches(MARK).count(), parent.clone()));
        let mut renamed: FxHashMap<String, String> = FxHashMap::default();
        for (parent, all) in families {
            let kept = renamed.get(&parent).cloned();
            let name = kept.unwrap_or_else(|| parent.clone());
            let was = self.0.get(&name);
            let old = was.map_or(&[][..], |f| &f.closures);
            let new: Vec<Closure> = all.iter().map(|(_, c)| *c).collect();
            let mut next = was.map_or(0, |f| f.next);
            let numbers = match was {
                None => new.iter().map(|c| c.number).collect(),
                Some(_) if distinct(&new) => numbers(old, &new, &mut next),
                Some(_) => shared(old, &new, &mut next),
            };
            let mut family = Family {
                closures: vec![],
                next,
            };
            for (&(def, closure), number) in all.iter().zip(numbers) {
                family.next = family.next.max(number + 1);
                family.closures.push(Closure { number, ..closure });
                let Some(Def::Fn(f)) = p.defs.get_mut(def) else {
                    continue;
                };
                let new = format!("{name}{MARK}{number}}}");
                if f.name != new {
                    renamed.insert(std::mem::replace(&mut f.name, new.clone()), new);
                }
            }
            now.0.insert(name, family);
        }
        now
    }
}

/// The numbers of the closures `new`, some of which have one number: those they had where none was
/// edited, else unused ones, so that no value made before runs another closure's code.
fn shared(old: &[Closure], new: &[Closure], next: &mut u32) -> Vec<u32> {
    let alike = |(a, b): (&Closure, &Closure)| a.text == b.text && a.captures == b.captures;
    if old.len() == new.len() && old.iter().zip(new).all(alike) {
        return old.iter().map(|c| c.number).collect();
    }
    let first = *next;
    let numbers: Vec<u32> = new.iter().map(|c| first + c.number).collect();
    *next = numbers.iter().map(|n| n + 1).max().unwrap_or(first);
    numbers
}

/// The number of each of the closures `new`, where the version before had `old`: that of the same
/// text, first in the longest row of them both have, then of those left, which moved; then that of the
/// next one left between the same two of that row, which is taken for the one edited, first where it
/// captures the same. `next`: the first unused number, for the others.
fn numbers(old: &[Closure], new: &[Closure], next: &mut u32) -> Vec<u32> {
    let alike = |a: &Closure, b: &Closure| a.text == b.text && a.captures == b.captures;
    // Those before the first edit and after the last one are in the row, whatever is between.
    let first = (old.iter().zip(new)).take_while(|(a, b)| alike(a, b));
    let first = first.count();
    let last = (old[first..].iter().rev().zip(new[first..].iter().rev()))
        .take_while(|(a, b)| alike(a, b))
        .count();
    let (before, old, after) = (
        &old[..first],
        &old[first..old.len() - last],
        &old[old.len() - last..],
    );
    let new = &new[first..new.len() - last];
    let (n, m) = (old.len(), new.len());
    let same = |i: usize, j: usize| alike(&old[i], &new[j]);
    // The length of the longest common row from `old[i]` and `new[j]` on.
    let mut row = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            row[i][j] = match same(i, j) {
                true => row[i + 1][j + 1] + 1,
                false => row[i + 1][j].max(row[i][j + 1]),
            };
        }
    }
    let mut out: Vec<Option<u32>> = vec![None; m];
    // Those left, each with how many of the row come before it.
    let (mut left, mut added) = (vec![], vec![]);
    let (mut i, mut j, mut pairs) = (0, 0, 0);
    while i < n || j < m {
        if i < n && j < m && same(i, j) {
            out[j] = Some(old[i].number);
            (i, j, pairs) = (i + 1, j + 1, pairs + 1);
        } else if j == m || (i < n && row[i + 1][j] >= row[i][j + 1]) {
            left.push((i, pairs));
            i += 1;
        } else {
            added.push((j, pairs));
            j += 1;
        }
    }
    let mut take = |is_it: &dyn Fn((usize, usize), (usize, usize)) -> bool| {
        added.retain(|&a| {
            let at = left.iter().position(|&l| is_it(l, a));
            if let Some(at) = at {
                out[a.0] = Some(old[left.remove(at).0].number);
            }
            at.is_none()
        });
    };
    take(&|(i, _), (j, _)| same(i, j));
    take(&|(i, p), (j, q)| p == q && old[i].captures == new[j].captures);
    // Edited to capture something else: the program restarts either way, and says why by this name.
    take(&|(_, p), (_, q)| p == q);
    let fresh = |number: Option<u32>| {
        number.unwrap_or_else(|| {
            *next += 1;
            *next - 1
        })
    };
    let between = out.into_iter().map(fresh);
    let kept = |of: &[Closure]| of.iter().map(|c| c.number).collect::<Vec<_>>();
    (kept(before).into_iter())
        .chain(between)
        .chain(kept(after))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Closures by a letter for the text and a digit for what they capture.
    fn row(of: &str, first: u32) -> Vec<Closure> {
        let of: Vec<char> = of.chars().filter(|c| *c != ' ').collect();
        (of.chunks(2).enumerate())
            .map(|(i, c)| Closure {
                number: first + i as u32,
                at: i as u32,
                text: c[0] as u64,
                captures: c[1] as u64,
            })
            .collect()
    }

    fn numbered(old: &str, new: &str) -> Vec<u32> {
        let old = row(old, 0);
        let mut next = old.len() as u32;
        numbers(&old, &row(new, 0), &mut next)
    }

    #[test]
    fn closures_left_alone_keep_their_numbers() {
        assert_eq!(numbered("a1 b2 c1", "a1 b2 c1"), [0, 1, 2]);
        assert_eq!(numbered("a1 b2 c1", "z0 a1 b2 c1"), [3, 0, 1, 2]);
        assert_eq!(numbered("a1 b2 c1", "a1 c1"), [0, 2]);
        assert_eq!(numbered("a1 b2 c1", "a1 z2 y9 c1"), [0, 1, 3, 2]);
        assert_eq!(numbered("a1 b1", "b1 a1"), [1, 0]);
        assert_eq!(numbered("a1 b2", "z1 b2 a1"), [2, 1, 0]);
        assert_eq!(numbered("", "a1 b2"), [0, 1]);
        // Edited to be like the one after it, or before it.
        assert_eq!(numbered("b1 a1", "a1 a1"), [0, 1]);
        assert_eq!(numbered("a1 b1", "a1 a1"), [0, 1]);
    }

    /// One edited and one added in the same save: by what they capture, else in their order.
    #[test]
    fn an_edited_closure_is_the_one_it_was() {
        assert_eq!(numbered("a1 b2", "a1 n7 e2"), [0, 2, 1]);
        assert_eq!(numbered("a1", "e2"), [0]);
        // One taken out here and one added there are two.
        assert_eq!(numbered("a1 b1", "b1 e1"), [1, 2]);
    }

    /// Two closures of one number get unused ones where one is edited, and share them still.
    #[test]
    fn closures_that_share_a_number_are_new_after_an_edit() {
        let of = |text: &str| -> Vec<Closure> {
            let numbers = [0, 0, 1];
            (row(text, 0).into_iter().zip(numbers))
                .map(|(c, number)| Closure { number, ..c })
                .collect()
        };
        let mut next = 2;
        assert_eq!(
            shared(&of("a1 b1 c1"), &of("a1 b1 c1"), &mut next),
            [0, 0, 1]
        );
        assert_eq!(
            shared(&of("a1 b1 c1"), &of("a1 z1 c1"), &mut next),
            [2, 2, 3]
        );
        assert_eq!(next, 4);
    }

    #[test]
    fn a_name_is_split_at_its_last_closure() {
        assert_eq!(
            split("f::{closure#2}::{closure#0}"),
            Some(("f::{closure#2}", 0))
        );
        assert_eq!(split("f"), None);
    }
}
