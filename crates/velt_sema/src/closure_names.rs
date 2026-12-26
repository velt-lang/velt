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
    /// A hash of the name of the variable it is declared as (`const f = () => …`).
    name: Option<u64>,
}

/// The variable a closure whose code comes after `before` is declared as.
fn declared(before: &str) -> Option<&str> {
    let line = before.rsplit(['\n', ';', '{', '}']).next()?.trim();
    let rest = (["const ", "let ", "var "].iter()).find_map(|k| line.strip_prefix(k))?;
    let name = rest.strip_suffix('=')?.split(':').next()?.trim();
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    (!name.is_empty() && name.chars().all(ident)).then_some(name)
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
            name: (text.get(..f.span.lo as usize))
                .and_then(declared)
                .map(hash),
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

/// A place in a row of closures, and the gap between those of the longest row that it is in.
type Place = (usize, usize);

/// The closures of neither row that are left, and the numbers given so far.
struct Pairs<'a> {
    old: &'a [Closure],
    left: Vec<Place>,
    added: Vec<Place>,
    out: Vec<Option<u32>>,
}

impl Pairs<'_> {
    /// Gives each of `added` that is one of `left`, as it is asked, that one's number.
    fn take(&mut self, is_it: impl Fn(Place, Place) -> bool) {
        let (old, left, out) = (self.old, &mut self.left, &mut self.out);
        self.added.retain(|&a| {
            let at = left.iter().position(|&l| is_it(l, a));
            if let Some(at) = at {
                out[a.0] = Some(old[left.remove(at).0].number);
            }
            at.is_none()
        });
    }
}

/// The number of each of the closures `new`, where the version before had `old`: that of the same
/// text, first in the longest row of them both have, then of those left, which moved; then that of the
/// one edited: declared by the same name, or left between the same two of that row, where that says
/// which one it is. `next`: the first unused number, for the others.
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
    let mut pairs = Pairs {
        old,
        left,
        added,
        out,
    };
    pairs.take(|(i, _), (j, _)| same(i, j));
    // Edited, by the name of its variable, where one alone has it.
    let one = |of: &[Closure], name| of.iter().filter(|c| c.name == name).count() == 1;
    pairs.take(|(i, _), (j, _)| {
        let (a, b) = (old[i], new[j]);
        a.name.is_some()
            && a.name == b.name
            && a.captures == b.captures
            && one(old, a.name)
            && one(new, a.name)
    });
    // By their order, where as many are left as were added: with one more or fewer, which of them
    // was edited can't be told, and a value made before must not run the code of another. Nor is one
    // the edited other that is declared under another name.
    let count = |of: &[(usize, usize)], all: &[Closure]| {
        let mut n: FxHashMap<(usize, u64), usize> = FxHashMap::default();
        for &(i, gap) in of {
            *n.entry((gap, all[i].captures)).or_default() += 1;
        }
        n
    };
    let (were, are) = (count(&pairs.left, old), count(&pairs.added, new));
    pairs.take(|(i, p), (j, q)| {
        let captures = old[i].captures;
        let other = old[i].name.zip(new[j].name).is_some_and(|(a, b)| a != b);
        p == q
            && !other
            && captures == new[j].captures
            && were.get(&(p, captures)) == are.get(&(q, captures))
    });
    // Edited to capture something else: the program restarts either way, and says why by this name.
    pairs.take(|(i, p), (j, q)| p == q && old[i].captures != new[j].captures);
    let fresh = |number: Option<u32>| {
        number.unwrap_or_else(|| {
            *next += 1;
            *next - 1
        })
    };
    let between = pairs.out.into_iter().map(fresh);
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
                name: None,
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
        // Which of two that capture the same it was can't be told: the old number is no one's.
        assert_eq!(numbered("a1", "n1 e1"), [1, 2]);
        assert_eq!(numbered("a1 b1", "e1"), [2]);
        assert_eq!(numbered("a1 b1", "e1 f1"), [0, 1]);
        // One taken out here and one added there are two.
        assert_eq!(numbered("a1 b1", "b1 e1"), [1, 2]);
    }

    /// `const f = () => 1` is the one edited to `const f = () => 2`, whatever is added before it.
    #[test]
    fn an_edited_closure_is_known_by_its_variable() {
        let named = |text: &str, names: &[u64]| -> Vec<Closure> {
            (row(text, 0).into_iter().zip(names))
                .map(|(c, &n)| Closure { name: Some(n), ..c })
                .collect()
        };
        let mut next = 1;
        let new = named("n1 e1", &[8, 7]);
        assert_eq!(numbers(&named("a1", &[7]), &new, &mut next), [1, 0]);
        assert_eq!(
            numbers(&named("a1", &[7]), &named("e1", &[8]), &mut next),
            [2]
        );
        assert_eq!(declared("f();\n  const tick: () => void = "), Some("tick"));
        assert_eq!(declared("f();\n  const tick: Tick = "), Some("tick"));
        assert_eq!(declared("f(); let tick = "), Some("tick"));
        assert_eq!(declared("const all = f("), None);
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
