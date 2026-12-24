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

use crate::ctx::Ctx;

impl Ctx<'_> {
    /// The seeds to check the program with again when this check counted a typed proxy's field
    /// read, or a write its object may refuse, as throwing and reports errors (module docs): they
    /// throw nothing in the functions refused as values not turned off yet, or else anywhere. What
    /// the checks so far found may rest on their errors, so the next check starts over.
    pub(crate) fn without_proxy_fields(&self) -> Option<super::FnTypeSeeds> {
        let s = &self.fn_sites;
        let counted = s.proxy_fields || s.view_refusals;
        let again = counted && !s.seeds.proxy_fields_off && crate::error_count(self) > 0;
        if !again {
            return None;
        }
        let off = &s.seeds.proxy_fields_off_in;
        let off_in = self.proxy_fields_off_fns(off, &s.proxy_refused, s.proxy_refused_unknown);
        crate::timings::mark(match off_in {
            Some(_) => {
                "mark: proxy field reads started over without their errors in some functions"
            }
            None => "mark: proxy field reads started over without their errors",
        });
        Some(super::FnTypeSeeds::without_proxy_fields(&s.seeds, off_in))
    }
}
