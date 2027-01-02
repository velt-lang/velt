//! An analysis moved to a text that says the same: where a file's text changed in its comments or blank
//! space alone, every name, type and scope is what it was, at another place.

use rustc_hash::FxHashMap;
use velt_common::{Diagnostic, Diagnostics, FileId, Span};

use super::members::{Extension, Member, Members, TypeMembers};
use super::{Analysis, DefRef};

/// One change of a file's text: from where, to where in the old text, and by how much what follows
/// moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shift {
    pub file: FileId,
    pub begins: u32,
    pub ends: u32,
    pub by: i64,
}

impl Shift {
    /// Where what begins at `lo` begins: a thing that stood right behind the change moves with it.
    pub fn lo(&self, lo: u32) -> u32 {
        match lo {
            lo if lo >= self.ends => (i64::from(lo) + self.by) as u32,
            lo => lo.min(self.begins),
        }
    }

    /// Where what ends at `hi` ends: a thing that ended right before the change stays, and so does the end
    /// of the file (`u32::MAX`, of a program's top level).
    pub fn hi(&self, hi: u32) -> u32 {
        match hi {
            hi if hi <= self.begins || hi == u32::MAX => hi,
            hi => self.lo(hi),
        }
    }

    pub fn span(&self, at: Span) -> Span {
        // (What has no place of its own is said at the top.)
        if at.file != self.file || (at.lo, at.hi) == (0, 0) {
            return at;
        }
        let lo = self.lo(at.lo);
        Span::new(at.file, lo, self.hi(at.hi).max(lo))
    }

    /// May a fix of `d` write text that the change is in? One that rewrites code copies parts of what
    /// stood there, comments too.
    pub fn may_be_in_a_fix(&self, d: &Diagnostic) -> bool {
        d.fixes.iter().any(|f| {
            let here = || (f.edits.iter().map(|(at, _)| at)).filter(|at| at.file == self.file);
            let (lo, hi) = (here().map(|at| at.lo).min(), here().map(|at| at.hi).max());
            let within =
                lo.is_some_and(|lo| lo <= self.ends) && hi.is_some_and(|hi| self.begins <= hi);
            let comment = |text: &String| text.contains("//") || text.contains("/*");
            within || f.edits.iter().any(|(_, text)| comment(text))
        })
    }

    pub fn diagnostics(&self, diags: &mut Diagnostics) {
        for d in diags {
            d.labels.iter_mut().for_each(|l| l.span = self.span(l.span));
            let edits = d.fixes.iter_mut().flat_map(|f| &mut f.edits);
            edits.for_each(|(at, _)| *at = self.span(*at));
        }
    }

    fn def(&self, def: &mut DefRef) {
        def.span = self.span(def.span);
    }

    fn named(&self, defs: &mut [(String, DefRef)]) {
        defs.iter_mut().for_each(|(_, d)| self.def(d));
    }

    fn keys<V>(&self, map: &mut FxHashMap<Span, V>) {
        let moved = std::mem::take(map).into_iter();
        *map = moved.map(|(at, v)| (self.span(at), v)).collect();
    }

    fn scopes(&self, of: &mut [(FileId, u32, u32, String, DefRef)]) {
        for (file, lo, hi, _, def) in of {
            if *file == self.file {
                (*lo, *hi) = (self.lo(*lo), self.hi(*hi));
            }
            self.def(def);
        }
    }

    fn members(&self, of: &mut Members) {
        // (Each field by its name: a new one says here whether it has places.)
        let Members {
            types,
            by_span,
            extensions,
            errors: _,
        } = of;
        let list = |members: &mut Vec<Member>| {
            members.iter_mut().for_each(|m| self.def(&mut m.def));
        };
        for t in types.values_mut() {
            let TypeMembers {
                instance,
                statics,
                kind: _,
                is_std: _,
            } = t;
            list(instance);
            list(statics);
        }
        for Extension {
            target: _,
            n: _,
            methods,
        } in extensions
        {
            list(methods);
        }
        self.keys(by_span);
    }
}

impl Analysis {
    /// Moves every place of `shift`'s file.
    pub fn shift(&mut self, shift: &Shift) {
        // (As above.)
        let Analysis {
            diagnostics,
            refs,
            types,
            contexts: _,
            locals,
            nested,
            module_items,
            prelude,
            files: _,
            def_types,
            jsx_tags,
            jsx_common,
            effects,
            names: _,
            members,
            type_index,
            ref_index,
            late_refused: _,
            asked: _,
        } = self;
        shift.diagnostics(diagnostics);
        for (at, def) in refs {
            *at = shift.span(*at);
            shift.def(def);
        }
        for (at, ..) in types {
            *at = shift.span(*at);
        }
        shift.scopes(locals);
        shift.scopes(nested);
        module_items.iter_mut().for_each(|m| shift.named(m));
        shift.named(prelude);
        shift.keys(def_types);
        for tags in jsx_tags.values_mut().chain(jsx_common.values_mut()) {
            if tags.iter().any(|(_, d, _)| d.span.file == shift.file) {
                let mut moved = tags.to_vec();
                moved.iter_mut().for_each(|(_, d, _)| shift.def(d));
                *tags = moved.into();
            }
        }
        shift.keys(effects);
        shift.members(members);
        type_index.take();
        ref_index.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_touches_the_change_keeps_its_ends() {
        let span = |lo, hi| Span::new(FileId(1), lo, hi);
        let of = |begins, ends, by| Shift {
            file: FileId(1),
            begins,
            ends,
            by,
        };
        // Put in at 5: what ended there stays, what began there goes on.
        let put = of(5, 5, 3);
        assert_eq!(put.span(span(2, 5)), span(2, 5));
        assert_eq!(put.span(span(5, 7)), span(8, 10));
        assert_eq!(put.span(span(2, 7)), span(2, 10));
        // Taken out from 5 to 8.
        let out = of(5, 8, -3);
        assert_eq!(out.span(span(2, 5)), span(2, 5));
        assert_eq!(out.span(span(8, 9)), span(5, 6));
        assert_eq!(out.span(span(6, 7)), span(5, 5));
        let other = Span::new(FileId(2), 8, 9);
        assert_eq!(out.span(other), other);
    }
}
