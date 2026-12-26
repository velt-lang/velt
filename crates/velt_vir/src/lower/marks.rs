//! Which questions functions asked, as marks: a question has a number in its pass, its answer is
//! noted once, and what a function asked is a list of numbers (record.rs).
//!
//! Lowering asks about 200 times per function what it asked before, so finding a question's
//! number must cost next to nothing: nearly every question is about one type or definition, or
//! about nothing, and has its number in a table by that ([`Pages`]); the rest are looked up.

use rustc_hash::FxHashMap;

use super::record::Said;

/// The numbers of the questions of one kind, by what they are about.
#[derive(Default)]
struct Kind {
    what: &'static str,
    /// About nothing: the number plus 1.
    alone: u32,
    /// About a type, a definition, an implementation, a function.
    by: [Pages; 4],
}

const PAGE: usize = 128;

/// Numbers by index, each plus 1 (0: none), in pages, as a kind is asked about few of all types.
#[derive(Default)]
struct Pages(Vec<Option<Box<[u32; PAGE]>>>);

impl Pages {
    #[inline]
    fn at(&mut self, i: usize) -> &mut u32 {
        let page = i / PAGE;
        if page >= self.0.len() {
            self.0.resize_with(page + 1, || None);
        }
        let page = self.0[page].get_or_insert_with(|| Box::new([0; PAGE]));
        &mut page[i % PAGE]
    }
}

/// A question, or a fact, of a pass.
#[derive(Clone, Debug)]
pub(super) struct Mark {
    pub what: &'static str,
    pub of: Said,
    /// The answer; of a fact, [`Said::Unsaid`].
    pub is: Said,
    /// It got another answer later: who asked it is not kept.
    pub varies: bool,
}

/// How many places the table of [`Marks::kind_at`] has.
const PLACES: usize = 1024;

/// The marks of a pass, of questions or of facts.
pub(super) struct Marks {
    pub all: Vec<Mark>,
    /// By mark: the last function that has it.
    last: Vec<u32>,
    kinds: Vec<Kind>,
    /// Kinds by the address they are known by (a name's, a field's).
    places: Box<[(usize, u32); PLACES]>,
    by_place: FxHashMap<usize, u32>,
    others: FxHashMap<(u32, Said), u32>,
    /// The marks of the functions being built, and of those done.
    pub open: Vec<u32>,
    pub done: Vec<u32>,
    /// How often one was marked.
    pub asked: u64,
}

impl Default for Marks {
    fn default() -> Self {
        Marks {
            all: vec![],
            last: vec![],
            kinds: vec![],
            places: Box::new([(0, 0); PLACES]),
            by_place: FxHashMap::default(),
            others: FxHashMap::default(),
            open: vec![],
            done: vec![],
            asked: 0,
        }
    }
}

impl Marks {
    /// The kind known by the address `place`, which `name` names.
    #[inline]
    pub(super) fn kind_at(&mut self, place: usize, name: impl FnOnce() -> &'static str) -> u32 {
        let slot = (place ^ (place >> 10)) % PLACES;
        let (at, kind) = self.places[slot];
        if at == place {
            return kind;
        }
        let kind = self.find_kind(place, name);
        self.places[slot] = (place, kind);
        kind
    }

    #[cold]
    fn find_kind(&mut self, place: usize, name: impl FnOnce() -> &'static str) -> u32 {
        if let Some(&kind) = self.by_place.get(&place) {
            return kind;
        }
        let what = name();
        let known = self.kinds.iter().position(|k| k.what == what);
        let kind = known.unwrap_or_else(|| {
            let kind = Kind {
                what,
                ..Kind::default()
            };
            self.kinds.push(kind);
            self.kinds.len() - 1
        }) as u32;
        self.by_place.insert(place, kind);
        kind
    }

    /// Mark that the function `serial` asked what `kind` asks about `of`: the mark, and whether it
    /// is new, for its answer to be noted ([`Self::answer`]).
    #[inline]
    pub(super) fn mark(&mut self, serial: u32, kind: u32, of: Said) -> (u32, bool) {
        self.asked += 1;
        let next = self.all.len() as u32;
        let k = &mut self.kinds[kind as usize];
        let at = match &of {
            Said::Ty(t) => k.by[0].at(t.0 as usize),
            Said::Def(d) => k.by[1].at(d.0 as usize),
            Said::Imp(i) => k.by[2].at(*i as usize),
            Said::Func(f) => k.by[3].at(f.0 as usize),
            Said::List(l) if l.is_empty() => &mut k.alone,
            _ => self.others.entry((kind, of.clone())).or_insert(0),
        };
        let (n, new) = match *at {
            0 => {
                *at = next + 1;
                self.last.push(0);
                self.all.push(Mark {
                    what: k.what,
                    of,
                    is: Said::Unsaid,
                    varies: false,
                });
                (next, true)
            }
            n => (n - 1, false),
        };
        let last = &mut self.last[n as usize];
        if *last != serial {
            *last = serial;
            self.open.push(n);
        }
        (n, new)
    }

    /// [`Self::mark`] of a question whose answer changes within the pass: one that got another
    /// answer is a mark of its own, so each function has the one it got.
    pub(super) fn mark_now(&mut self, serial: u32, kind: u32, of: Said, is: Said) {
        self.asked += 1;
        let next = self.all.len() as u32;
        let key = (kind, Said::List(vec![of, is]));
        let n = match self.others.get(&key) {
            Some(&n) => n - 1,
            None => {
                let Said::List(both) = &key.1 else {
                    unreachable!("ICE: a question and its answer")
                };
                self.last.push(0);
                self.all.push(Mark {
                    what: self.kinds[kind as usize].what,
                    of: both[0].clone(),
                    is: both[1].clone(),
                    varies: false,
                });
                self.others.insert(key, next + 1);
                next
            }
        };
        let last = &mut self.last[n as usize];
        if *last != serial {
            *last = serial;
            self.open.push(n);
        }
    }

    /// The marks of the innermost function, from `start` on, are done: where.
    pub(super) fn close(&mut self, start: usize) -> (u32, u32) {
        let from = self.done.len() as u32;
        self.done.extend_from_slice(&self.open[start..]);
        self.open.truncate(start);
        (from, self.done.len() as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two functions of a pass that got different answers to one question have each its own.
    #[test]
    fn a_function_has_the_answer_it_got() {
        let mut marks = Marks::default();
        let kind = marks.kind_at(8, || "made yet");
        let mut asks = |serial, is| {
            let start = marks.open.len();
            marks.mark_now(serial, kind, Said::Num(7), Said::Num(is));
            marks.mark_now(serial, kind, Said::Num(7), Said::Num(is));
            marks.close(start)
        };
        let lists = [asks(1, 0), asks(2, 1), asks(3, 0)];
        let answers = lists.map(|(from, to)| {
            let of = &marks.done[from as usize..to as usize];
            assert_eq!(of.len(), 1, "asked twice, noted once");
            marks.all[of[0] as usize].is.clone()
        });
        assert_eq!(answers, [0, 1, 0].map(Said::Num));
        assert_eq!(marks.all.len(), 2);
    }
}
