//! The errors of a typed proxy's field reads and writes (#4396). In a program that makes a
//! proxy, a field of a value that may be one is read through the `get` trap, and a user body
//! counts the read as throwing what the trap throws (`FnCx::proxy_field_src`), so a caller's
//! `catch` takes it, as in JavaScript. A function that reads such a field then throws, and may be
//! used where a function type allows no throw (a named function passed as a `sort` comparator):
//! a program the check without these errors accepts would be refused. So they are never a compile
//! error: a check that counted one and reports errors checks the program again with the reads
//! throwing nothing ([`Ctx::without_proxy_fields`]), where a trap's error ends the process as
//! uncaught, as before.

use crate::ctx::Ctx;

impl Ctx<'_> {
    /// The seeds to check the program with again when this check counted a typed proxy's field
    /// read as throwing and reports errors: the reads throw nothing there (module docs). What the
    /// checks so far found may rest on their errors, so the next check starts over.
    pub(crate) fn without_proxy_fields(&self) -> Option<super::FnTypeSeeds> {
        let s = &self.fn_sites;
        let again = s.proxy_fields && !s.seeds.proxy_fields_off && crate::error_count(self) > 0;
        if again {
            crate::timings::mark("mark: proxy field reads started over without their errors");
        }
        again.then(|| super::FnTypeSeeds::without_proxy_fields(s.seeds.any_calls_off))
    }
}
