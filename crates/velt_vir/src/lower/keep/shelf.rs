//! Functions of other programs that stand for this one's (#5249). In a pass that only finds the
//! counted types (`Cx::sketches`) a function's code is thrown away: what counts is what it tells
//! and which functions it calls. One whose questions all have the answers here that a book
//! (rows.rs) has for it tells and calls the same, so it isn't lowered.

use std::cell::RefCell;
use std::rc::Rc;

use rustc_hash::FxHashMap;
use velt_sema::hir::{DefId, TyId};

use super::again::CHANGING;
use super::book::{Book, BookFn};
use super::code::{Code as _, In};
use super::read::Reader;
use super::unsay::Unsay;
use crate::lower::async_fn::AsyncInfo;
use crate::lower::record::{self, Said, Say as _};
use crate::lower::{Cx, FuncId, VtableKey, Work};
use crate::vir::{Function, Linkage, Ty};

/// A book open at one pass of a program.
pub(in crate::lower) struct Shelf {
    book: Rc<Book>,
    reader: RefCell<Reader>,
    /// The functions by the print of what they are built for, those with their code apart.
    works: FxHashMap<(u64, bool), Vec<u32>>,
    /// Whether a question has the same answer here, by number, once asked.
    answers: RefCell<Vec<Option<bool>>>,
}

impl Shelf {
    pub(in crate::lower) fn new(book: &Rc<Book>, cx: &Cx) -> Shelf {
        let mut works: FxHashMap<(u64, bool), Vec<u32>> = FxHashMap::default();
        for i in 0..book.len() {
            if let Some(f) = book.function(i) {
                works.entry((f.print, f.last)).or_default().push(i as u32);
            }
        }
        Shelf {
            book: book.clone(),
            reader: RefCell::new(Reader::new(book.clone(), cx)),
            works,
            answers: RefCell::new(vec![None; book.questions()]),
        }
    }
}

impl Cx<'_> {
    pub(in crate::lower) fn open_shelf(&mut self, book: &Rc<Book>) {
        self.shelf = Some(Rc::new(Shelf::new(book, self)));
        self.agg_ids = (self.aggs.iter().zip(0..))
            .map(|(l, i)| {
                (
                    crate::lower::layout::agg_key(l.clone()),
                    crate::vir::AggId(i),
                )
            })
            .collect();
    }

    /// Tells what `work`, function `fid`, would tell, and calls what it would call, when the
    /// shelf has it; whether it has.
    pub(in crate::lower) fn told_by_another(&mut self, fid: FuncId, work: &Work) -> bool {
        let Some(shelf) = self.shelf.clone() else {
            return false;
        };
        // Of the program as a whole: what its other functions did before decides them.
        if matches!(
            work,
            Work::Main
                | Work::SyncMainRoot
                | Work::MainFinish
                | Work::MainFailed
                | Work::ModuleInit(..)
                | Work::ModuleDrop
                | Work::ModuleAccess(_)
                | Work::StaticsDrop
                | Work::CExport(_)
        ) || matches!(work, Work::Glue(g, _) if g.is_fn_table() || g.is_late())
        {
            return false;
        }
        let _quiet = record::pause();
        // Without its code, which counts only where the pass keeps what it builds.
        let whole = !self.sketches();
        let print = self.print_said(&work.say());
        let Some(versions) = print.and_then(|p| shelf.works.get(&(p, whole))) else {
            return false;
        };
        for &i in versions {
            let Some(f) = shelf.book.function(i as usize) else {
                continue;
            };
            if self.asks_the_same_as(&shelf, f, work) && self.tells_as(&shelf, f, fid).is_some() {
                let symbol = shelf.book.symbol(i as usize).to_string();
                self.funcs[fid.0 as usize] =
                    Some(Function::new(symbol, vec![], Ty::Unit, Linkage::Internal));
                if whole {
                    self.fetch.push((fid, i));
                }
                return true;
            }
        }
        false
    }

    /// Fills in the code of the functions the pass has from the shelf, once it is the last.
    pub(in crate::lower) fn fetch_code(&mut self) {
        let Some(shelf) = self.shelf.clone() else {
            return;
        };
        for (fid, i) in std::mem::take(&mut self.fetch) {
            let f = shelf.book.function(i as usize);
            let code = f.and_then(|f| shelf.book.code_of(f)).unwrap_or_default();
            let mut from = In {
                cx: self,
                reader: &mut shelf.reader.borrow_mut(),
                bytes: code,
                file: None,
            };
            let f = Function::get(&mut from)
                .unwrap_or_else(|| crate::lower::ice("kept code that can't be read"));
            self.funcs[fid.0 as usize] = Some(f);
        }
        if !self.queue.is_empty() {
            crate::lower::ice("kept code calls a function it didn't tell");
        }
    }

    /// Is `f` built for `work`, and has each of its questions the answer here that it had?
    fn asks_the_same_as(&mut self, shelf: &Shelf, f: BookFn, work: &Work) -> bool {
        let said = shelf.reader.borrow_mut().said(self, f.work);
        if said.and_then(|s| Work::unsay(&s)).as_ref() != Some(work) {
            return false;
        }
        let asked = shelf.book.asked_by(f);
        asked.is_some_and(|all| {
            all.iter()
                .all(|q| self.has_the_answer(shelf, *q) == Some(true))
        })
    }

    fn has_the_answer(&mut self, shelf: &Shelf, q: u32) -> Option<bool> {
        if let Some(known) = shelf.answers.borrow()[q as usize] {
            return Some(known);
        }
        let asked = shelf.book.asked(q)?;
        let what = shelf.book.text(asked.what)?;
        let of = shelf.reader.borrow_mut().said(self, asked.of);
        // Asking may build a function (a frame), which asks in turn.
        let now = of.and_then(|of| self.ask_again(what, &of));
        let same = now.and_then(|now| self.print_said(&now)) == Some(asked.is);
        if !CHANGING.contains(&what) {
            shelf.answers.borrow_mut()[q as usize] = Some(same);
        }
        Some(same)
    }

    /// Tells what `f` told; `None` when something can't be told here: `fid` is lowered then, and
    /// tells the rest itself.
    fn tells_as(&mut self, shelf: &Shelf, f: BookFn, fid: FuncId) -> Option<()> {
        for &t in shelf.book.told_by(f)? {
            let (what, of) = shelf.book.told(t)?;
            let of = shelf.reader.borrow_mut().said(self, of)?;
            let what = shelf.book.text(what)?;
            self.tell_again(fid, what, &of)?;
        }
        Some(())
    }

    /// `fid` tells `what` about `of` (record.rs `told_field`, `named`).
    fn tell_again(&mut self, fid: FuncId, what: &str, of: &Said) -> Option<()> {
        match what {
            // Read back, it is there (`Reader`).
            "callee" => return FuncId::unsay(of).map(|_| ()),
            "table" => {
                self.vtable(VtableKey::unsay(of)?);
            }
            "cycle_desc" => {
                self.cycle_desc(TyId::unsay(of)?);
            }
            "display" => {
                self.class_display(DefId::unsay(of)?);
            }
            "module" => {
                self.module_desc();
            }
            "generator" => {
                let (def, targs) = <(DefId, Vec<TyId>)>::unsay(of)?;
                let info = self.async_info(def, &targs)?;
                self.gen_table(def, &targs, &info);
            }
            "frame_is" => {
                let (def, targs, info) = <(DefId, Vec<TyId>, Said)>::unsay(of)?;
                let (state, inputs, result, ctx) = Unsay::unsay(&info)?;
                let info = AsyncInfo {
                    poll: fid,
                    state,
                    inputs,
                    result,
                    ctx,
                };
                self.asyncs.insert((def, targs), info);
            }
            // Only code has them.
            "debug_type" => {}
            "dispatches" => {
                let (slot, iface) = <(i128, DefId)>::unsay(of)?;
                self.demand_iface_glue(slot, iface);
            }
            "class_glue" => {
                let (slot, class) = <(i128, DefId)>::unsay(of)?;
                self.glue_slots.used_by(fid, slot, class);
            }
            "c_fn" => return self.note_c_fn(DefId::unsay(of)?),
            "unique_param" => {
                let (i, t) = <(u32, TyId)>::unsay(of)?;
                self.unique_params.push((fid, i, t));
            }
            "by_ref_param" => {
                self.by_ref_params.insert(Unsay::unsay(of)?);
            }
            "rest_closure" => {
                self.rest_closures.insert(DefId::unsay(of)?);
            }
            "heap_hook" => self.lower_heap_hook(&String::unsay(of)?),
            "sched" => self.sched_does(crate::lower::sched::doing(&String::unsay(of)?)?),
            "closure_parent" => {
                let (closure, parent, read) = <(DefId, Option<DefId>, bool)>::unsay(of)?;
                self.closure_parents.insert(closure, (parent, read));
            }
            _ => return self.facts.tell(what, of),
        }
        Some(())
    }
}
