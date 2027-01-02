//! What lowering goes by of a function it has built, once the body is put away or handed over:
//! noted while the body is there ([`Noted::of`]).

use crate::notes::FnNotes;
use crate::vir::{Callee, FuncId, Function, Terminator};

use super::Cx;

/// See the module docs.
#[derive(Clone, Default)]
pub(super) struct Noted {
    pub refers: FnNotes,
    /// Whether it calls through a pointer.
    pub through_pointer: bool,
    /// The files its statements are from (kept_places.rs).
    pub files: Vec<super::kept::InFile>,
}

impl Noted {
    pub fn of(f: &Function) -> Noted {
        let through = |t: &Terminator| {
            matches!(
                t,
                Terminator::Call {
                    callee: Callee::Ptr(_),
                    ..
                }
            )
        };
        Noted {
            refers: FnNotes::of(f),
            through_pointer: f.blocks.iter().any(|b| through(&b.term)),
            files: super::kept::files_of(f),
        }
    }
}

impl Cx<'_> {
    /// Function `fid` is built: what the pass asks of it later is noted, and in a program that has
    /// [`super::LowerOptions::packs_after`] its body is put away, and those before it, so that the bodies
    /// of a large one are never in memory all at once.
    pub(super) fn built(&mut self, fid: FuncId, mut func: Function) {
        let i = fid.0 as usize;
        self.noted.remove(&fid);
        if self.puts_away() {
            self.noted.insert(fid, Noted::of(&func));
            func.pack_noting();
        }
        self.packed += 1;
        self.funcs[i] = Some(func);
        if self.packs_after == Some(self.packed) {
            self.put_away_all();
        }
    }

    /// Whether the next function built is put away.
    pub(super) fn puts_away(&self) -> bool {
        self.packs_after.is_some_and(|n| self.packed >= n)
    }

    /// The bodies built so far, put away: the program is a large one after all.
    fn put_away_all(&mut self) {
        for (i, func) in self.funcs.iter_mut().enumerate() {
            if let Some(func) = func.as_mut().filter(|f| !f.blocks.is_empty()) {
                self.noted.insert(FuncId(i as u32), Noted::of(func));
                func.pack_noting();
            }
        }
    }

    /// What is noted of function `fid`, built already.
    pub(super) fn noted(&self, fid: FuncId) -> std::borrow::Cow<'_, Noted> {
        match self.noted.get(&fid) {
            Some(n) => std::borrow::Cow::Borrowed(n),
            None => {
                let f = self.funcs[fid.0 as usize].as_ref();
                std::borrow::Cow::Owned(f.map_or_else(Noted::default, |f| Noted::of(&f.whole())))
            }
        }
    }
}
