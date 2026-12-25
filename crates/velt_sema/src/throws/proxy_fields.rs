//! The errors of a typed proxy's field reads and writes (#4396). In a program that makes a
//! proxy, a field of a value that may be one is read through the `get` trap, and a user body
//! counts the read as throwing what the trap throws (`FnCx::proxy_field_src`), so a caller's
//! `catch` takes it, as in JavaScript. A function that reads such a field then throws, and may be
//! used where a function type allows no throw (a named function passed as a `sort` comparator):
//! a program the check without these errors accepts would be refused. So they are never a compile
//! error: a check that counted one and reports errors checks the program again with the reads
//! of the functions it refused as values, and of those they name, throwing nothing, where a
//! trap's error ends the process as uncaught, as before; the other reads keep their errors
//! (`proxy_field_fns` has the rule). When that is not enough, the reads throw nothing anywhere
//! ([`Ctx::without_proxy_fields`]).

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;

/// What the note of an error at the last check says (`checks::clause_violation`).
pub(super) const HIT_LIMIT: &str = "that inference hit its limit";

impl Ctx<'_> {
    /// Before a check is given up for counting what proxies' traps throw: where the inference of
    /// function types' errors hit its limit in it (#6066). When the program compiles without
    /// them, a `catch` behind that place misses the trap's error, which is said here. `None` in a
    /// program without a `catch`.
    pub(crate) fn missed_at_limit(&self) -> Option<Diagnostic> {
        let limit = |d: &&Diagnostic| d.notes.iter().any(|n| n.contains(HIT_LIMIT));
        let d = self.diags.iter().filter(|d| d.is_error()).find(limit)?;
        let at = d.labels.first().map_or(Span::DUMMY, |l| l.span);
        let own = |s: &Span| {
            let module = self.modules.iter().find(|m| m.file == s.file);
            module.is_some_and(|m| !m.is_std && !m.is_dependency())
        };
        self.catch_spans.iter().any(own).then(|| {
            let msg = "a `catch` misses what a proxy's trap throws through this function";
            let mut w = Diagnostic::warning(msg, at)
                .with_note("such an error ends the program as uncaught here. Node catches it");
            w.notes.extend(d.notes.iter().cloned());
            w
        })
    }

    /// The seeds to check the program with again when this check counted a typed proxy's field
    /// read, or a write its object may refuse, as throwing and reports errors (module docs): they
    /// throw nothing in the functions refused as values not turned off yet, or else anywhere, as
    /// when the errors are `stuck`: all there after the last start with more functions too. What the
    /// checks so far found may rest on their errors, so the next check starts over.
    ///
    /// Where only writes counted and no function was refused, that is left to
    /// [`Self::without_view_refusals`], which takes no check of its own.
    pub(crate) fn without_proxy_fields(&self, stuck: bool) -> Option<super::FnTypeSeeds> {
        let s = &self.fn_sites;
        let refused = !s.proxy_refused.is_empty() || s.proxy_refused_unknown;
        let counted = s.proxy_fields || (s.view_refusals && refused);
        let again = counted && !s.seeds.proxy_fields_off && crate::error_count(self) > 0;
        if !again {
            return None;
        }
        let off = &s.seeds.proxy_fields_off_in;
        let off_in = match stuck && !off.is_empty() {
            true => None,
            false => self.proxy_fields_off_fns(off, &s.proxy_refused, s.proxy_refused_unknown),
        };
        crate::timings::mark(match off_in {
            Some(_) => {
                "mark: proxy field reads started over without their errors in some functions"
            }
            None => "mark: proxy field reads started over without their errors",
        });
        Some(super::FnTypeSeeds::without_proxy_fields(&s.seeds, off_in))
    }

    /// The seeds to start over with for a check that isn't followed by the search for the functions
    /// the errors come from (`crate::ide`).
    pub(crate) fn start_over(&self) -> Option<super::FnTypeSeeds> {
        self.without_any_calls(false)
            .or_else(|| self.without_proxy_fields(false))
            .or_else(|| self.only_without_view_refusals())
    }

    /// `seeds`, to start over with, in which no write its object may refuse throws, when this
    /// check counted one and reports errors.
    pub(crate) fn without_view_refusals(
        &self,
        mut seeds: super::FnTypeSeeds,
    ) -> super::FnTypeSeeds {
        let counted = self.fn_sites.view_refusals && crate::error_count(self) > 0;
        seeds.view_refusals_off |= counted;
        seeds
    }

    /// The seeds to start over with for those writes alone.
    pub(crate) fn only_without_view_refusals(&self) -> Option<super::FnTypeSeeds> {
        let s = &self.fn_sites;
        if !s.view_refusals || crate::error_count(self) == 0 {
            return None;
        }
        crate::timings::mark("mark: writes of records started over without their errors");
        Some(super::FnTypeSeeds::without_view_refusals(&s.seeds))
    }
}
