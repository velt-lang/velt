//! The numbers of closures over the versions of a program that `velt dev` runs. A closure is named
//! by its place among those of the function it is in (`main::{closure#1}`), so one written before it
//! gives it another number, and a value made before the edit would run another closure's code: the
//! program would have to restart. Each version after the first is renamed here, before it is lowered:
//! a closure the edit left alone keeps its number, an edited one takes the number of the one it was,
//! and a new one gets a number no version has used in that function.
//!
//! Which one an edited closure was has to be certain: it has the name of a constant or variable that no
//! other in the function has, or it is the only one edited, added or taken out where it stands, in the
//! closure around it, or literals alone were edited in all of them. Where it isn't, it is a new one, and the one before is gone, as is one that
//! captures something else now, whose values have another environment: those go on with their old code
//! ([`LeftClosure`]), as they would else run the code of a closure they never were.
//!
//! Everything but [`FnDef::name`] refers to a closure by its definition, so its name is all there is
//! to change.
//!
//! [`FnDef::name`]: crate::hir::FnDef::name
//!
//! The slots of the module state keep their places and keys with them ([`slots`]).

mod slots;

use std::cmp::Reverse;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHasher};
use velt_common::chunks::{self, Chunks};
use velt_common::{FileId, SourceFile, SourceMap, Span};

use crate::hir::{Def, Program};

const MARK: &str = "::{closure#";

/// The closures of a version, by the function each is in directly, and the slots of its module state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClosureNames(FxHashMap<String, Family>, slots::SlotNames);

/// The closures of one function, in the order of the source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Family {
    closures: Vec<Closure>,
    /// The first number no version has used.
    next: u32,
    /// The closures of the version before that are others now, as they capture something else.
    left: Vec<LeftClosure>,
    /// The version these are of has the function. One that it lacks is kept for a version that has it again,
    /// as values the running program made before may still call its closures.
    here: bool,
}

/// A closure of the version before that this one lacks: it captures something else now, which makes it a
/// new one with a number of its own, or it is gone. Values of it keep the code and the environment they
/// have; the function around it makes new ones of the other, or none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftClosure {
    /// The name it had (`Page::{closure#3}`).
    pub was: String,
    /// The closures of the version before that it was written in, by their names: their code made its values, as
    /// that of the function around them all did. (All closures of a function are numbered in one row.)
    pub within: Vec<String>,
    /// What the one in its place is declared as, if it is.
    pub declared: Option<String>,
    /// Where the one in its place is. `None`: it is gone.
    pub span: Option<Span>,
}

impl ClosureNames {
    /// The closures of the version before that this one has others for, in the order of the source.
    pub fn left(&self) -> Vec<&LeftClosure> {
        let mut all: Vec<_> = self.0.values().flat_map(|f| &f.left).collect();
        all.sort_unstable_by_key(|l| (l.span.map(|s| (s.file.0, s.lo)), &l.was));
        all
    }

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
                left: _,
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
        self.1.write(&mut out);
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
                left: vec![],
                here: true,
            };
            Some((name, family))
        })?;
        let slots = slots::SlotNames::read(&mut c)?;
        c.0.is_empty()
            .then(|| ClosureNames(families.into_iter().collect(), slots))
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
    /// A hash of what it captures: names, ways, and how its environment holds them.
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
                // How the environment holds it: a variable two closures change is a cell.
                let held = local.map(|l| (l.boxed, l.weak));
                (name, format!("{:?}", c.mode), held, c.counted)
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

    /// Has each function of this version, which a build of the sources of `running` gave, its closures by the numbers
    /// they have there? One that this lacks says nothing: a version made of others by saves goes on having functions
    /// of std that nothing calls any more. (Whether the code is the same is asked of the functions.)
    pub fn are_of(&self, running: &ClosureNames) -> bool {
        let numbers = |f: &Family| f.closures.iter().map(|c| c.number).collect::<Vec<_>>();
        (self.0.iter().filter(|(_, family)| family.here))
            .all(|(name, family)| running.0.get(name).map(numbers) == Some(numbers(family)))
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
        let mut now = ClosureNames(self.0.clone(), slots::SlotNames::of(p));
        now.0.values_mut().for_each(|f| f.left.clear());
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

    /// Renames the closures of `p`, the version after this one, as the module docs say, and gives its
    /// slots their places. Its names are those then. `in_place`: the edit changed literals alone, and
    /// each closure is the one in its place, as [`ClosureNames::with_literals`] has it.
    pub fn renumber(&self, p: &mut Program, sm: &SourceMap, in_place: bool) -> ClosureNames {
        let mut now = ClosureNames(self.0.clone(), self.1.place(p));
        now.0.values_mut().for_each(|f| {
            f.here = false;
            f.left.clear();
        });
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
            let mut left = vec![];
            let numbers = match was {
                None => new.iter().map(|c| c.number).collect(),
                Some(_) if old.len() == new.len() && (in_place || literals_alone(old, &new)) => {
                    old.iter().map(|c| c.number).collect()
                }
                Some(_) if distinct(&new) => numbers(old, &new, (&mut next, &mut left)),
                Some(_) => shared(old, &new, &mut next),
            };
            let left = (left.into_iter())
                .map(|(i, j): (usize, Option<usize>)| {
                    let span = j.and_then(|j| match p.defs.get(all[j].0) {
                        Some(Def::Fn(f)) => Some(f.span),
                        _ => None,
                    });
                    let before = span.and_then(|s| sm.get(s.file).text().get(..s.lo as usize));
                    LeftClosure {
                        was: format!("{name}{MARK}{}}}", old[i].number),
                        within: within(old, i, &name),
                        declared: before.and_then(declared).map(String::from),
                        span,
                    }
                })
                .collect();
            let mut family = Family {
                closures: vec![],
                next,
                left,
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
        // Those of a function that makes none any more.
        for (name, family) in now.0.iter_mut() {
            if !family.here && self.0.get(name).is_some_and(|f| f.here) {
                // None of them has its number again: values made before may keep it for good.
                let old = std::mem::take(&mut family.closures);
                let gone = old.iter().enumerate().map(|(i, c)| LeftClosure {
                    was: format!("{name}{MARK}{}}}", c.number),
                    within: within(&old, i, name),
                    declared: None,
                    span: None,
                });
                family.left = gone.collect();
            }
        }
        now
    }
}

/// The names of those of `all`, the closures of the function `name`, that number `i` of them is written in.
fn within(all: &[Closure], i: usize, name: &str) -> Vec<String> {
    let of = &all[i];
    let around =
        |c: &&Closure| c.at <= of.at && of.end <= c.end && (c.at, c.end) != (of.at, of.end);
    (all.iter().filter(around))
        .map(|c| format!("{name}{MARK}{}}}", c.number))
        .collect()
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
/// was ([`pairs`]), else an unused one. `next`: the first of those. One that captures something else now
/// has another environment than the values made before, so it is a new one: those keep their code.
/// `left`: which of `old` have no number in `new`, with the one in their place.
fn numbers(
    old: &[Closure],
    new: &[Closure],
    (next, left): (&mut u32, &mut Vec<(usize, Option<usize>)>),
) -> Vec<u32> {
    let pairs = pairs(old, new);
    let mut place: Vec<Option<usize>> = vec![None; old.len()];
    let mut numbers = vec![];
    let mut stays = vec![false; old.len()];
    for (j, was) in pairs.into_iter().enumerate() {
        if let Some(i) = was {
            place[i] = Some(j);
            stays[i] = old[i].captures == new[j].captures;
        }
        numbers.push(match was.filter(|&i| stays[i]) {
            Some(i) => old[i].number,
            None => {
                *next += 1;
                *next - 1
            }
        });
    }
    left.extend((place.into_iter().enumerate()).filter(|(i, _)| !stays[*i]));
    numbers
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
/// an edit of a closure is one of all those around it.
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
mod tests;
