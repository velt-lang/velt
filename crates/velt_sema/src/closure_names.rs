//! The numbers of closures over the versions of a program that `velt dev` runs. A closure is named
//! by its place among those of the function it is in (`main::{closure#1}`), so one written before it
//! gives it another number, and a value made before the edit would run another closure's code: the
//! program would have to restart. Each version after the first is renamed here, before it is lowered:
//! a closure the edit left alone keeps its number, an edited one takes the number of the one it was,
//! and a new one gets a number no version has used in that function.
//!
//! Which one an edited closure was has to be certain: it has the name of a constant or variable that no
//! other in the function has, or it is the only one edited, added or taken out where it stands, in the
//! closure around it, or literals alone were edited in all of them. Where it isn't, it is a new one, and the one before is gone: the program restarts, which is always right,
//! where a value made before the edit would else run the code of a closure it never was.
//!
//! Everything but [`FnDef::name`] refers to a closure by its definition, so its name is all there is
//! to change.
//!
//! [`FnDef::name`]: crate::hir::FnDef::name

use std::cmp::Reverse;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHasher};
use velt_common::chunks::{self, Chunks};
use velt_common::{FileId, SourceFile, SourceMap};

use crate::hir::{Def, Program};

const MARK: &str = "::{closure#";

/// The closures of a version, by the function each is in directly.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClosureNames(FxHashMap<String, Family>);

/// The closures of one function, in the order of the source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Family {
    closures: Vec<Closure>,
    /// The first number no version has used.
    next: u32,
    /// The version these are of has the function. One that it lacks is kept for a version that has it again,
    /// as values the running program made before may still call its closures.
    here: bool,
}

impl ClosureNames {
    /// These names for another process of the same executable, which starts with this version
    /// ([`ClosureNames::read`]): no value of an earlier one is there, so nothing goes along of closures this
    /// version lacks, and the first free number is the one after its own.
    pub fn written(&self) -> Vec<u8> {
        let mut out = vec![];
        let here: Vec<_> = self.0.iter().filter(|(_, f)| f.here).collect();
        chunks::list(&mut out, here.into_iter(), |out, (name, family)| {
            let Family {
                closures,
                next: _,
                here: _,
            } = family;
            chunks::put(out, name.as_bytes());
            chunks::list(out, closures.iter(), |out, c| {
                let Closure {
                    number,
                    at,
                    end,
                    text,
                    shape,
                    captures,
                    name,
                } = *c;
                for n in [number, at, end] {
                    chunks::number(out, u64::from(n));
                }
                for n in [text, shape, captures] {
                    chunks::number(out, n);
                }
                chunks::list(out, name.iter(), |out, n| chunks::number(out, *n));
            });
        });
        out
    }

    /// The names [`ClosureNames::written`] wrote; `None` for anything else.
    pub fn read(bytes: &[u8]) -> Option<ClosureNames> {
        let small = |c: &mut Chunks| u32::try_from(c.number()?).ok();
        let mut c = Chunks(bytes);
        let families = c.list(|c| {
            let name = c.text()?;
            let closures: Vec<Closure> = c.list(|c| {
                Some(Closure {
                    number: small(c)?,
                    at: small(c)?,
                    end: small(c)?,
                    text: c.number()?,
                    shape: c.number()?,
                    captures: c.number()?,
                    name: c.list(Chunks::number)?.pop(),
                })
            })?;
            let next = closures.iter().map(|c| c.number.saturating_add(1)).max();
            let family = Family {
                closures,
                next: next.unwrap_or(0),
                here: true,
            };
            Some((name, family))
        })?;
        c.0.is_empty()
            .then(|| ClosureNames(families.into_iter().collect()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Closure {
    number: u32,
    /// Where it starts and ends in its file.
    at: u32,
    end: u32,
    /// A hash of its source text.
    text: u64,
    /// A hash of its source text without the literals in it ([`without_literals`]).
    shape: u64,
    /// A hash of what it captures: names and ways.
    captures: u64,
    /// A hash of the name it is declared as (`const tick = () => …`).
    name: Option<u64>,
}

/// The text of `file` from `lo` to `hi` as it was written, without the room for edits.
fn written(file: &SourceFile, lo: u32, hi: u32) -> String {
    let mut out = String::new();
    let mut from = lo;
    for (at, len) in file.room().gaps(lo, hi).chain([(hi, 0)]) {
        out.push_str((file.text().get(from as usize..at as usize)).unwrap_or(""));
        from = at + len;
    }
    out
}

/// `text` with each number in it as `0` and each text empty: two that are alike so differ in their
/// literals alone. `None` where a `/` may begin a regular expression, or end an element of JSX, whose
/// text may have a quote in it that begins no literal.
fn without_literals(text: &str) -> Option<String> {
    let mut out = String::new();
    // How many braces are open in the value of each template around the place.
    let mut templates: Vec<u32> = vec![];
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let in_template = c == '`' || (c == '}' && templates.last() == Some(&0));
        match c {
            '/' => return None,
            '"' | '\'' => loop {
                match chars.next()? {
                    '\\' => drop(chars.next()),
                    '\n' => return None,
                    end if end == c => break,
                    _ => {}
                }
            },
            '{' => templates
                .iter_mut()
                .rev()
                .take(1)
                .for_each(|open| *open += 1),
            '}' if !in_template => templates
                .iter_mut()
                .rev()
                .take(1)
                .for_each(|open| *open -= 1),
            _ => {}
        }
        if in_template {
            if c == '}' {
                templates.pop();
            }
            loop {
                match chars.next()? {
                    '\\' => drop(chars.next()),
                    '`' => break,
                    '$' if chars.peek() == Some(&'{') => {
                        chars.next();
                        out.push('$');
                        templates.push(0);
                        break;
                    }
                    _ => {}
                }
            }
        }
        let in_word =
            (out.chars().next_back()).is_some_and(|b| b.is_alphanumeric() || b == '_' || b == '$');
        if c.is_ascii_digit() && !in_word {
            while chars
                .next_if(|c| c.is_alphanumeric() || matches!(c, '.' | '_'))
                .is_some()
            {}
            out.push('0');
            continue;
        }
        out.push(c);
    }
    Some(out)
}

/// The name that a function literal after `before` is declared as.
fn declared(before: &str) -> Option<&str> {
    let before = before.trim_end();
    let before = before.strip_suffix("async").map_or(before, str::trim_end);
    let head = before.strip_suffix('=')?;
    let start = head.rfind(['\n', ';', '{', '}']).map_or(0, |i| i + 1);
    let line = head[start..].trim_start();
    let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
    let line = (line.strip_prefix("const ")).or_else(|| line.strip_prefix("let "))?;
    let line = line.trim_start();
    let end = line.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'));
    let (name, rest) = line.split_at(end.unwrap_or(line.len()));
    let rest = rest.trim_start();
    (!name.is_empty() && (rest.is_empty() || rest.starts_with(':'))).then_some(name)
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
        let file = sm.get(f.span.file);
        let captures: Vec<_> = (f.captures.iter())
            .map(|c| {
                let local = f.body.locals.get(c.inner.0 as usize);
                // (A hidden local has the place it is made for in its name: `<chain@1204>`.)
                let name = local.map(|l| l.name.split('@').next());
                (name, format!("{:?}", c.mode))
            })
            .collect();
        let text = written(file, f.span.lo, f.span.hi);
        let closure = Closure {
            number,
            at: f.span.lo,
            end: f.span.hi,
            shape: hash(without_literals(&text).as_ref().unwrap_or(&text)),
            text: hash(text),
            captures: hash(&captures),
            name: (file.text().get(..f.span.lo as usize))
                .and_then(declared)
                .map(hash),
        };
        let family = found.entry(parent.to_string()).or_default();
        family.push((i, closure));
    }
    for all in found.values_mut() {
        all.sort_unstable_by_key(|(i, c)| (c.at, Reverse(c.end), c.number, *i));
    }
    found
}

/// Has each of the closures its own number? Two of one are not told apart by it ([`shared`]).
fn distinct(all: &[Closure]) -> bool {
    let mut seen = rustc_hash::FxHashSet::default();
    all.iter().all(|c| seen.insert(c.number))
}

impl ClosureNames {
    /// Are the closures of `other` those of this version, by function and number, and no more?
    pub fn has_those_of(&self, other: &ClosureNames) -> bool {
        let numbers = |of: &ClosureNames| {
            let mut all: Vec<(String, u32)> = (of.0.iter())
                .flat_map(|(f, family)| family.closures.iter().map(|c| (f.clone(), c.number)))
                .collect();
            all.sort_unstable();
            all
        };
        numbers(self) == numbers(other)
    }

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
            if distinct(&all) && changed_places(&family.closures, &all) {
                return None;
            }
            family.closures = all;
        }
        Some(now)
    }

    /// Renames the closures of `p`, the version after this one, as the module docs say. Its names
    /// are those then. `in_place`: the edit changed literals alone, and each closure is the one in its
    /// place, as [`ClosureNames::with_literals`] has it.
    pub fn renumber(&self, p: &mut Program, sm: &SourceMap, in_place: bool) -> ClosureNames {
        let mut now = self.clone();
        now.0.values_mut().for_each(|f| f.here = false);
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
                Some(_) if old.len() == new.len() && (in_place || literals_alone(old, &new)) => {
                    old.iter().map(|c| c.number).collect()
                }
                Some(_) if distinct(&new) => numbers(old, &new, &mut next),
                Some(_) => shared(old, &new, &mut next),
            };
            let mut family = Family {
                closures: vec![],
                next,
                here: true,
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

/// Do the closures `new` differ from those in their places in literals alone, none of them being what
/// another one was?
fn literals_alone(old: &[Closure], new: &[Closure]) -> bool {
    let is = |(a, b): (&Closure, &Closure)| a.shape == b.shape && a.captures == b.captures;
    old.iter().zip(new).all(is) && !changed_places(old, new)
}

/// Is one of the closures `new` now what another one of `old` was, where each is the one in its
/// place: the edit changed literals alone?
fn changed_places(old: &[Closure], new: &[Closure]) -> bool {
    let is = |a: &Closure, b: &Closure| a.text == b.text && a.captures == b.captures;
    let mut edited = (old.iter().zip(new)).filter(|(a, b)| !is(a, b));
    old.len() != new.len() || edited.any(|(_, b)| old.iter().any(|a| is(a, b)))
}

/// A table larger than this, of the closures of two versions against each other, is not made: which
/// of thousands of edited ones each was is asked by text and name alone.
const TABLE: usize = 1 << 20;

/// The number of each of the closures `new`, where the version before had `old`: that of the one it
/// was ([`pairs`]), else an unused one. `next`: the first of those.
fn numbers(old: &[Closure], new: &[Closure], next: &mut u32) -> Vec<u32> {
    let number = |was: Option<usize>| {
        was.map(|i| old[i].number).unwrap_or_else(|| {
            *next += 1;
            *next - 1
        })
    };
    pairs(old, new).into_iter().map(number).collect()
}

/// Which of `old` each of the closures `new` was: the one of the same text, first in the longest row
/// of them both have, then of those left, which moved; then the one of the same name; then the one
/// that was edited where it stands ([`edited_in_place`]).
fn pairs(old: &[Closure], new: &[Closure]) -> Vec<Option<usize>> {
    let alike =
        |i: usize, j: usize| old[i].text == new[j].text && old[i].captures == new[j].captures;
    let mut was: Vec<Option<usize>> = vec![None; new.len()];
    // Those before the first edit and after the last one are in the row, whatever is between.
    let short = old.len().min(new.len());
    let first = (0..short).take_while(|&i| alike(i, i)).count();
    let last = (1..=short - first).take_while(|k| alike(old.len() - k, new.len() - k));
    let last = last.count();
    (0..first).for_each(|i| was[i] = Some(i));
    (1..=last).for_each(|k| was[new.len() - k] = Some(old.len() - k));
    let (n, m) = (old.len() - last, new.len() - last);
    if (n - first).saturating_mul(m - first) <= TABLE {
        // The length of the longest common row from `old[first + i]` and `new[first + j]` on.
        let mut row = vec![vec![0u32; m - first + 1]; n - first + 1];
        for i in (0..n - first).rev() {
            for j in (0..m - first).rev() {
                row[i][j] = match alike(first + i, first + j) {
                    true => row[i + 1][j + 1] + 1,
                    false => row[i + 1][j].max(row[i][j + 1]),
                };
            }
        }
        let (mut i, mut j) = (first, first);
        while i < n && j < m {
            if alike(i, j) {
                was[j] = Some(i);
                (i, j) = (i + 1, j + 1);
            } else if row[i + 1 - first][j - first] >= row[i - first][j + 1 - first] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    let mut left: FxHashMap<(u64, u64), VecDeque<usize>> = FxHashMap::default();
    let mut taken = vec![false; old.len()];
    was.iter().flatten().for_each(|&i| taken[i] = true);
    for (i, c) in old.iter().enumerate().filter(|(i, _)| !taken[*i]) {
        left.entry((c.text, c.captures)).or_default().push_back(i);
    }
    for (c, was) in new.iter().zip(&mut was).filter(|(_, was)| was.is_none()) {
        *was = (left.get_mut(&(c.text, c.captures))).and_then(VecDeque::pop_front);
    }
    was.iter().flatten().for_each(|&i| taken[i] = true);
    // The names that one closure has in each version, and which that is.
    let mut names: FxHashMap<u64, [Vec<usize>; 2]> = FxHashMap::default();
    for (version, all) in [old, new].into_iter().enumerate() {
        for (i, c) in all.iter().enumerate() {
            if let Some(name) = c.name {
                names.entry(name).or_default()[version].push(i);
            }
        }
    }
    for of in names.values() {
        if let ([i], [j]) = (&of[0][..], &of[1][..]) {
            if !taken[*i] && was[*j].is_none() {
                (was[*j], taken[*i]) = (Some(*i), true);
            }
        }
    }
    edited_in_place(old, new, &mut was, &mut taken);
    was
}

/// Finds which of `old` those of the closures `new` were that no text and no name told: the only one
/// left between two others that stayed, of those directly in the same closure (or in none), where
/// it is the only one there in the new version too. The closures around one are seen to before it:
/// an edit of a closure is one of all those around it. (One edited to capture something else
/// restarts the program all the same, which says why by this name.)
fn edited_in_place(
    old: &[Closure],
    new: &[Closure],
    was: &mut [Option<usize>],
    taken: &mut [bool],
) {
    let (old_in, new_in) = (Within::of(old), Within::of(new));
    for j in 0..new.len() {
        if was[j].is_some() {
            continue;
        }
        let around = match new_in.around[j] {
            None => None,
            Some(outer) => match was[outer] {
                None => continue,
                was => was,
            },
        };
        let beside = &new_in.directly[&new_in.around[j]];
        let stood = old_in.directly.get(&around).map_or(&[][..], |all| all);
        let at = new_in.place[j];
        // Where the ones before and after it were: it is not the only one if they are new as well.
        let place = |k: usize| was[beside[k]].filter(|&i| old_in.around[i] == around);
        let from = match at.checked_sub(1).map(place) {
            None => 0,
            Some(None) => continue,
            Some(Some(i)) => old_in.place[i] + 1,
        };
        let to = match (at + 1 < beside.len()).then(|| place(at + 1)) {
            None => stood.len(),
            Some(None) => continue,
            Some(Some(i)) => old_in.place[i],
        };
        let mut left = (stood.get(from..to).unwrap_or(&[]).iter()).filter(|&&i| !taken[i]);
        if let (Some(&i), None) = (left.next(), left.next()) {
            if old[i].name == new[j].name {
                (was[j], taken[i]) = (Some(i), true);
            }
        }
    }
}

/// Which closures of a version are in which others of it.
struct Within {
    /// The innermost one around each.
    around: Vec<Option<usize>>,
    /// Those directly in each, and those in none, in order.
    directly: FxHashMap<Option<usize>, Vec<usize>>,
    /// The place of each among those.
    place: Vec<usize>,
}

impl Within {
    fn of(all: &[Closure]) -> Within {
        let mut within = Within {
            around: vec![],
            directly: FxHashMap::default(),
            place: vec![],
        };
        let mut open: Vec<usize> = vec![];
        for (i, c) in all.iter().enumerate() {
            while open
                .last()
                .is_some_and(|&o| all[o].end < c.end || all[o].end <= c.at)
            {
                open.pop();
            }
            let around = open.last().copied();
            let beside = within.directly.entry(around).or_default();
            within.place.push(beside.len());
            beside.push(i);
            within.around.push(around);
            open.push(i);
        }
        within
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Closures by a letter for the text and a digit for what they capture, after the name of one that
    /// has one: `n=a1`. Those in brackets are in the one before them, whose text has theirs in it:
    /// `a1 [ b1 c1 ]`.
    fn row(of: &str, first: u32) -> Vec<Closure> {
        let words: Vec<&str> = of.split_whitespace().collect();
        let mut out: Vec<Closure> = vec![];
        for (at, word) in words.iter().enumerate() {
            if matches!(*word, "[" | "]") {
                continue;
            }
            let (name, c) = (word.split_once('=')).map_or((None, *word), |(n, c)| (Some(n), c));
            let mut end = at + 1;
            if words.get(end) == Some(&"[") {
                let mut open = 0;
                end += (words[end..].iter())
                    .take_while(|w| {
                        open += i32::from(**w == "[") - i32::from(**w == "]");
                        open > 0
                    })
                    .count();
            }
            out.push(Closure {
                number: first + out.len() as u32,
                at: at as u32,
                end: end as u32,
                text: hash((&c[..1], &words[at + 1..end])),
                shape: hash(c[..1].to_lowercase()),
                captures: hash(&c[1..]),
                name: name.map(hash),
            });
        }
        out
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
        assert_eq!(numbered("a1 b2 c1", "a1 z2 y9 c1"), [0, 3, 4, 2]);
        assert_eq!(numbered("a1 b1", "b1 a1"), [1, 0]);
        assert_eq!(numbered("a1 b2", "z1 b2 a1"), [2, 1, 0]);
        assert_eq!(numbered("", "a1 b2"), [0, 1]);
        // Edited to be like the one after it, or before it.
        assert_eq!(numbered("b1 a1", "a1 a1"), [0, 1]);
        assert_eq!(numbered("a1 b1", "a1 a1"), [0, 1]);
    }

    #[test]
    fn an_edited_closure_is_the_one_it_was() {
        assert_eq!(numbered("a1", "e2"), [0]);
        assert_eq!(numbered("a1 b1 c1", "a1 e1 c1 z1"), [0, 1, 2, 3]);
        assert_eq!(numbered("a1 b1 c1", "e1 b1 f1"), [0, 1, 2]);
        // By its name, wherever it is and whatever else changed.
        assert_eq!(numbered("t=a1", "c=n1 t=e1"), [1, 0]);
        assert_eq!(numbered("t=a1 u=b1", "u=f1 z1 t=e1"), [1, 2, 0]);
        // The one beside it is the only other one there then.
        assert_eq!(numbered("t=a1 b1", "t=e1 f1"), [0, 1]);
    }

    /// An edit of a closure in others is one of those as well: each is the only one where it stands.
    #[test]
    fn an_edited_closure_in_others_is_the_one_it_was() {
        assert_eq!(numbered("a1 [ b1 ]", "a1 [ e1 ]"), [0, 1]);
        assert_eq!(
            numbered("a1 [ b1 [ c1 d1 ] ]", "a1 [ b1 [ c1 e1 ] ]"),
            [0, 1, 2, 3]
        );
        assert_eq!(
            numbered("a1 [ b1 c1 ] d1", "a1 [ n1 b1 c1 ] d1"),
            [0, 4, 1, 2, 3]
        );
        assert_eq!(numbered("a1 [ b1 c1 ]", "a1 [ b1 ]"), [0, 1]);
        assert_eq!(
            numbered("t=a1 [ b1 ] c1 [ d1 ]", "n1 t=a1 [ e1 ] c1 [ d1 ]"),
            [4, 0, 1, 2, 3]
        );
        // Two edited in one, or two around them.
        assert_eq!(numbered("a1 [ b1 c1 ]", "a1 [ e1 f1 ]"), [0, 3, 4]);
        assert_eq!(
            numbered("a1 [ b1 ] c1 [ d1 ]", "a1 [ e1 ] c1 [ f1 ]"),
            [4, 5, 6, 7]
        );
        // One taken out of a closure and one written in another.
        assert_eq!(
            numbered("a1 [ b1 ] m1 c1 [ d1 ]", "a1 m1 c1 [ d1 e1 ]"),
            [0, 2, 3, 4, 5]
        );
    }

    /// Nothing says which of two an edited closure was: neither is taken for it, whatever they
    /// capture.
    #[test]
    fn a_closure_that_may_be_another_one_is_new() {
        assert_eq!(numbered("a1", "n1 e1"), [1, 2]);
        assert_eq!(numbered("a1 b2", "a1 n7 e2"), [0, 2, 3]);
        assert_eq!(numbered("a1 b1", "e1"), [2]);
        assert_eq!(numbered("a1 b1", "c1 f1"), [2, 3]);
        assert_eq!(numbered("a1 b1", "c1 e1 f1"), [2, 3, 4]);
        // Declared as something else, or no more.
        assert_eq!(numbered("t=a1", "u=e1"), [1]);
        assert_eq!(numbered("t=a1", "e1"), [1]);
        // Two have the name.
        assert_eq!(numbered("t=a1 t=b1", "t=e1 t=f1"), [2, 3]);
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

    /// Literals alone changed, so each is the one in its place, but where one is now what another was.
    #[test]
    fn closures_with_other_literals_change_places() {
        let places = |old: &str, new: &str| changed_places(&row(old, 0), &row(new, 0));
        assert!(!places("a1 b1", "c1 d1"));
        assert!(!places("a1 a1", "a1 b1"));
        assert!(places("a1 b1", "b1 a1"));
        assert!(places("a1 b1", "b1 c1"));
    }

    /// Whether or not the check says so. (A capital is the letter with other literals.)
    #[test]
    fn closures_edited_in_literals_alone_are_those_in_their_places() {
        let alone = |old: &str, new: &str| literals_alone(&row(old, 0), &row(new, 0));
        assert!(alone("a1 b1", "A1 B1"));
        assert!(alone("a1 a1", "A1 a1"));
        assert!(!alone("a1 b1", "A1 c1"));
        assert!(!alone("a1 b1", "A1 B2"));
        // Each would be what the other one was.
        assert!(!alone("a1 A1", "A1 a1"));
    }

    #[test]
    fn a_text_is_compared_without_its_literals() {
        let same = |a: &str, b: &str| {
            let (a, b) = (without_literals(a), without_literals(b));
            assert!(a.is_some() && b.is_some(), "{a:?} {b:?}");
            a == b
        };
        assert!(same("() => f(\"a\", 1)", "() => f(\"b, 2\", 20.5e3)"));
        assert!(same("f('it\\'s')", "f('')"));
        assert!(same("`a ${n + 1} b`", "`c { ${n + 2}`"));
        assert!(same("`${{ a: `x${1}` }}y`", "`${{ a: `z${2}` }}`"));
        assert!(!same("`a ${n}`", "`a ${m}`"));
        assert!(!same("f(\"a\")", "g(\"a\")"));
        assert!(!same("f(x1)", "f(x2)"));
        assert!(!same("`${a}`", "`${a}${a}`"));
        for none in [
            "a / b",
            "<p>it's</p>",
            "x.match(/'/)",
            "// it's",
            "\"a",
            "`a",
        ] {
            assert_eq!(without_literals(none), None, "{none}");
        }
    }

    /// Thousands of closures that all changed are told by text and name, without a table.
    #[test]
    fn thousands_of_edited_closures_are_numbered() {
        let all = |version: u32| -> Vec<Closure> {
            (0..5000)
                .map(|i| Closure {
                    number: i,
                    at: 2 * i,
                    end: 2 * i + 1,
                    text: hash((i, version)),
                    shape: hash((i, version)),
                    captures: 0,
                    name: (i % 4 == 0).then(|| hash(i)),
                })
                .collect()
        };
        let mut next = 5000;
        let numbers = numbers(&all(0), &all(1), &mut next);
        for (i, &number) in numbers.iter().enumerate() {
            assert!(if i % 4 == 0 {
                number == i as u32
            } else {
                number >= 5000
            });
        }
    }

    #[test]
    fn a_closure_has_the_name_it_is_declared_as() {
        assert_eq!(declared("f(); const tick = "), Some("tick"));
        assert_eq!(declared("{\n  export const tick = async "), Some("tick"));
        assert_eq!(declared("let t$: () => void ="), Some("t$"));
        assert_eq!(declared("  tick = "), None);
        assert_eq!(declared("const [a, b] = "), None);
        assert_eq!(declared("const same = a == "), None);
        assert_eq!(declared("const tick = wrap("), None);
        assert_eq!(declared("on(\"x\", "), None);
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
