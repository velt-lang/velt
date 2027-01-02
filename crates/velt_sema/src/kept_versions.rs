//! The versions made since the kept check (`crate::kept`): the one the finished program at hand is of, and that of
//! the last reload, until it is taken in.

use crate::ctx::Ctx;
use crate::kept_literals::Bodies;
use crate::kept_more::More;
use crate::kept_orders::Orders;
use crate::kept_rules::CHECKS;

/// A version made since the kept check.
#[derive(Clone, Default)]
pub(crate) struct Version {
    /// The bodies that differ from the kept check's, as checked.
    pub bodies: Bodies,
    /// Its diagnostics, where they aren't the kept check's.
    pub said: Option<velt_common::Diagnostics>,
    /// The std modules that were loaded for it, besides the kept check's, when its bodies were checked, in order:
    /// they say which definition a number past the kept check's is.
    pub loads: Vec<usize>,
    /// The definitions it has more than the kept check, which say the same.
    pub more: More,
    /// What its bodies reach of std is more than the kept check has (`crate::kept_again::reaches_more`).
    pub more_of_std: bool,
    /// The orders its literals write their keys in, where they may be others than the kept check's.
    pub orders: Option<Orders>,
}

impl Version {
    /// The version with `bodies`, checked in `cx` with the modules `loads` and the definitions `more`, whose
    /// diagnostics are `said`; and [`Self::more_of_std`].
    pub fn of(
        cx: &Ctx,
        bodies: Bodies,
        (loads, more, more_of_std): (Vec<usize>, More, bool),
        said: &[velt_common::Diagnostic],
    ) -> Version {
        Version {
            bodies,
            loads,
            more,
            more_of_std,
            said: Some(said.to_vec()),
            orders: Some(Orders::of(cx)),
        }
    }

    pub fn with_said(mut self, said: &[velt_common::Diagnostic]) -> Version {
        self.said = Some(said.to_vec());
        self
    }
}

pub(crate) struct Versions {
    /// The one the finished program at hand is of; `None` when that isn't known.
    pub last: Option<Version>,
    /// That of the last reload, until it is taken in ([`KeptCheck::taken`]).
    pub next: Option<Version>,
    /// The numbers of the finished program at hand, and of the last reload's, until it is taken in.
    pub numbers: crate::kept_numbers::KeptNumbers,
    pub next_numbers: crate::kept_numbers::KeptNumbers,
    /// Why the last reload's edit isn't one of literals alone ([`Versions::edit`]).
    pub more_than_literals: Option<String>,
    /// Why the last reload's passes that keep answers went over the whole program
    /// ([`crate::kept_rules`]); `None`: they didn't.
    pub over_all: Option<String>,
    /// The same of the checks that go down the calls of generic code (`crate::kept_calls`).
    pub calls_over_all: Option<&'static str>,
    /// The same of those that look at one body at a time (`crate::kept_block`).
    pub block_over_all: Option<&'static str>,
    /// Why the last reload asked every closure what it changes; `None`: only those the edit reaches.
    pub captures_over_all: Option<&'static str>,
    /// Why the graph of the libraries' functions was made again (`ownership::Libraries`).
    pub libraries_walked: Option<&'static str>,
    /// The same of the look for views of objects (`crate::view_refusal::kept`).
    pub views_over_all: Option<&'static str>,
    /// Why the last reload asked the passes over the whole program (`crate::kept_within`); `None`: it didn't.
    pub not_within: Option<&'static str>,
}

impl Default for Versions {
    fn default() -> Self {
        Versions {
            last: Some(Version::default()),
            next: None,
            numbers: Default::default(),
            next_numbers: Default::default(),
            more_than_literals: None,
            over_all: None,
            calls_over_all: None,
            block_over_all: None,
            captures_over_all: None,
            libraries_walked: None,
            views_over_all: None,
            not_within: None,
        }
    }
}

impl crate::KeptCheck {
    /// The version the last reload gave is the one the finished program at hand is of: what the
    /// next save is compared with ([`Reloaded::Literals`]).
    pub fn taken(&self) {
        let mut versions = self.versions.borrow_mut();
        versions.last = versions.next.take();
        versions.numbers = std::mem::take(&mut versions.next_numbers);
    }

    /// Gives `program`, the last reload's, whose edits are in `files`, the numbers of `before`, the version it is
    /// made after (`crate::kept_numbers`), or leaves it its own, and says why. `types`: `before`'s, and after them
    /// those its lowering made.
    pub fn align(
        &self,
        (before, types): (&crate::hir::Program, &crate::hir::TyTable),
        program: &mut crate::hir::Program,
        files: &[velt_common::FileId],
    ) -> Result<crate::Aligned, String> {
        let mut versions = self.versions.borrow_mut();
        let (numbers, done) = crate::kept_numbers::align((before, types), program, files)?;
        versions.next_numbers = numbers;
        Ok(done)
    }

    /// Is `program`, which this check made of its sources just now, `running`, the finished program at hand, which
    /// another kept check and the saves since made? Then the next reload can go on from this one: it knows the numbers
    /// that one has. `types`: as in [`Self::align`]. `Err`: in what it isn't.
    pub fn stands_for(
        &self,
        (running, types): (&crate::hir::Program, &crate::hir::TyTable),
        program: &mut crate::hir::Program,
    ) -> Result<(), String> {
        let done = self.align((running, types), program, &[])?;
        if let Some(why) = (done.apart).or_else(|| crate::kept_numbers::differs(running, program)) {
            return Err(why);
        }
        let mut versions = self.versions.borrow_mut();
        versions.numbers = std::mem::take(&mut versions.next_numbers);
        Ok(())
    }

    /// Why the last reload that made a program inferred the modes of the whole of it; `None`: only of
    /// the edited functions and those they change.
    pub fn over_the_whole_program(&self) -> Option<String> {
        let over_all = self.versions.borrow().over_all.clone();
        over_all.filter(|why| !why.starts_with(CHECKS))
    }

    /// Why the checks that go down the calls of generic code went over the whole program in that reload;
    /// `None`: they were left out.
    pub fn calls_over_the_whole_program(&self) -> Option<&'static str> {
        self.versions.borrow().calls_over_all
    }

    /// Why the libraries' functions were walked again for the async closures in that reload; `None`: it went on
    /// from the graph kept of them.
    pub fn libraries_walked_again(&self) -> Option<&'static str> {
        self.versions.borrow().libraries_walked
    }

    /// Why the passes that look at one body at a time went over the whole program in that reload; `None`: they
    /// looked at the functions asked again alone.
    pub fn block_over_the_whole_program(&self) -> Option<&'static str> {
        self.versions.borrow().block_over_all
    }

    /// Why that reload looked for the views of objects the whole program may make; `None`: it took the kept
    /// check's answer.
    pub fn views_over_the_whole_program(&self) -> Option<&'static str> {
        self.versions.borrow().views_over_all
    }

    /// Why the last [`KeptCheck::reload`] asked the passes over the whole program: `None`, the edit stays within
    /// its functions (or changes values alone).
    pub fn not_within_its_functions(&self) -> Option<&'static str> {
        self.versions.borrow().not_within
    }

    /// Why the last [`KeptCheck::reload`] asked every closure of the program whether it changes what it
    /// captured, if it did: `None`, only those the edit reaches. For tests.
    pub fn captures_over_the_whole_program(&self) -> Option<&'static str> {
        self.versions.borrow().captures_over_all
    }

    /// Why a check after the modes went over the whole program in that reload, though the modes
    /// didn't.
    pub fn checks_over_the_whole_program(&self) -> Option<String> {
        let over_all = self.versions.borrow().over_all.clone();
        over_all.and_then(|why| Some(why.strip_prefix(CHECKS)?.to_string()))
    }

    /// What of the last reload's edit was more than literals, when it was asked for one of literals
    /// alone and made the program instead.
    pub fn more_than_literals(&self) -> Option<String> {
        self.versions.borrow().more_than_literals.clone()
    }

    /// The edit of literals couldn't be made in the finished program, for `why`, and the program is made instead.
    pub fn not_as_literals(&self, why: String) {
        self.versions.borrow_mut().more_than_literals = Some(why);
    }
}

impl Versions {
    /// Notes what [`left_of_passes`] says of the last reload.
    pub(crate) fn passes_left(&mut self, left: [Option<&'static str>; 6]) {
        [
            self.calls_over_all,
            self.block_over_all,
            self.libraries_walked,
            self.captures_over_all,
            self.views_over_all,
            self.not_within,
        ] = left;
    }
}

/// Why the last check's passes that keep answers went over the whole program: the checks that go down the
/// calls, the passes of one body, the libraries' graph, the walks of captures
/// and the look for views. Each `None`: it didn't.
pub(crate) fn left_of_passes() -> [Option<&'static str>; 6] {
    [
        crate::kept_calls::left(),
        crate::kept_block::left(),
        crate::ownership::libraries_left(),
        crate::ownership::captures_left(),
        crate::view_refusal::kept::left(),
        crate::kept_within::take_left(),
    ]
}
