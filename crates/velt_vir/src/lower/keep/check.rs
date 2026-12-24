//! Checks of what keeping functions rests on (`VELT_ASKED_AGAIN`), for the tests: each question of
//! a pass has its answer when it is asked again (again.rs), and a book of the pass, read back, has
//! what its functions asked and told.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::again::CHANGING;
use super::book::Book;
use super::read::Reader;
use super::rows::Writer;
use super::unsay::Unsay as _;
use crate::lower::record::Asked;
use crate::lower::{Cx, FuncId, Work};

/// How the questions of one pass did when asked again, for the test of the table
/// (`VELT_ASKED_AGAIN`).
#[derive(Default)]
struct Again {
    /// Per question kind: asked, without an answer, with another one.
    kinds: FxHashMap<&'static str, [usize; 3]>,
    /// Some of those with another answer.
    wrong: Vec<String>,
}

impl std::fmt::Display for Again {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut kinds: Vec<_> = self.kinds.iter().collect();
        kinds.sort();
        for (what, [all, none, wrong]) in kinds {
            writeln!(f, "again {what} {all} {none} {wrong}")?;
        }
        self.wrong
            .iter()
            .try_for_each(|w| writeln!(f, "again-wrong {w}"))
    }
}

/// Questions with prints of what they are about and of their answers.
type Asks = FxHashSet<(String, u64, u64)>;

impl Cx<'_> {
    /// Asks every question of `asked` again.
    fn check_again(&mut self, asked: &FxHashMap<FuncId, Asked>) -> Again {
        let mut out = Again::default();
        let mut seen = FxHashSet::default();
        let all = asked.values().filter(|a| a.own.is_none());
        for (what, of, is) in all.flat_map(|a| &a.questions) {
            if !seen.insert((*what, of, is)) {
                continue;
            }
            let now = self.ask_again(what, of);
            let n = out.kinds.entry(what).or_default();
            n[0] += 1;
            match now {
                Some(now) if now == *is || CHANGING.contains(what) => {}
                Some(now) => {
                    n[2] += 1;
                    if n[2] <= 5 {
                        let mut text = format!("{what} ");
                        self.spell_said(of, &mut text);
                        text.push_str(": ");
                        self.spell_said(is, &mut text);
                        text.push_str(" now ");
                        self.spell_said(&now, &mut text);
                        out.wrong.push(text);
                    }
                }
                None => n[1] += 1,
            }
        }
        out
    }

    /// Writes what `asked` has into a book and reads it back: how many functions come back, and
    /// what is wrong with them.
    fn check_book(&mut self, asked: &FxHashMap<FuncId, Asked>) -> (usize, Vec<String>) {
        let mut w = Writer::default();
        self.write_book(asked, false, &mut w);
        let Some(book) = Book::from_bytes(&w.done().to_bytes()).map(Rc::new) else {
            return (0, vec!["it can't be read back".into()]);
        };
        let mut reader = Reader::new(book.clone(), self);
        let (mut read, mut wrong) = (0, vec![]);
        for i in 0..book.len() {
            match self.check_function(&mut reader, &book, i, asked) {
                Ok(()) => read += 1,
                // It names something in a way that finds nothing here: it would be lowered.
                Err("") => {}
                Err(why) => wrong.push(format!("{}: {why}", book.symbol(i))),
            }
        }
        (read, wrong)
    }

    /// Whether function `i` of `book` comes back as it was; an empty reason where some part of it
    /// can't be found.
    fn check_function(
        &mut self,
        reader: &mut Reader,
        book: &Book,
        i: usize,
        asked: &FxHashMap<FuncId, Asked>,
    ) -> Result<(), &'static str> {
        let f = book.function(i).ok_or("no function")?;
        let said = reader.said(self, f.work).ok_or("")?;
        if self.print_said(&said) != Some(f.print) {
            return Err("its work has another print");
        }
        let work = Work::unsay(&said).ok_or("not a work")?;
        let fid = *self.work_map.get(&work).ok_or("another work")?;
        let was = asked.get(&fid).ok_or("it asked nothing")?;
        let (mut theirs, mut ours) = (Asks::default(), Asks::default());
        for q in book.asked_by(f).ok_or("no questions")? {
            let q = book.asked(*q).ok_or("no question")?;
            let of = reader.said(self, q.of).ok_or("")?;
            let of = self.print_said(&of).ok_or("a question without a print")?;
            let what = book.text(q.what).ok_or("a question without a name")?;
            theirs.insert((what.into(), of, q.is));
        }
        for t in book.told_by(f).ok_or("told nothing")? {
            let (what, of) = book.told(*t).ok_or("nothing told")?;
            let of = reader.said(self, of).ok_or("")?;
            let of = self.print_said(&of).ok_or("told without a print")?;
            let what = book.text(what).ok_or("told without a name")?;
            theirs.insert((what.into(), of, 0));
        }
        let print = "it asked something without a print";
        for (what, of, is) in &was.questions {
            let of = self.print_said(of).ok_or(print)?;
            let is = self.print_said(is).ok_or(print)?;
            ours.insert(((*what).into(), of, is));
        }
        for (what, of) in &was.told {
            ours.insert(((*what).into(), self.print_said(of).ok_or(print)?, 0));
        }
        match theirs == ours {
            true => Ok(()),
            false => Err("it asked or told something else"),
        }
    }
}

/// Prints how the questions of the pass do when asked again and what its book lacks, where
/// `VELT_ASKED_AGAIN` asks for it.
pub(in crate::lower) fn report(cx: &mut Cx, asked: &FxHashMap<FuncId, Asked>) {
    if std::env::var_os("VELT_ASKED_AGAIN").is_none() {
        return;
    }
    eprint!("{}", cx.check_again(asked));
    let own = asked.values().filter(|a| a.own.is_some()).count();
    let (kept, wrong) = cx.check_book(asked);
    eprintln!("again-book {} {kept}", asked.len() - own);
    for w in wrong.iter().take(20) {
        eprintln!("again-wrong {w}");
    }
}
