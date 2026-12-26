//! What each definition's own code writes ([`FieldWrites`], replaceable.rs): one scan of every
//! body, kept by definition, so that a reload of `velt dev` scans the bodies it edits alone
//! ([`Cx::field_writes_again`]).

use velt_sema::hir::{self, DefId};

use super::super::ctor_writes::LateWrites;
use super::super::record::Overview;
use super::super::{loose, Cx};
use super::{ctor_this, FieldWrites, Scan};

impl Cx<'_> {
    /// The writes to fields of the whole program: of every body, also what no code of it needs.
    pub(in crate::lower) fn scan_field_writes(&mut self, o: Overview<'_>) -> FieldWrites {
        self.asking(|cx| cx.scan_all_field_writes(o))
    }

    fn scan_all_field_writes(&mut self, o: Overview<'_>) -> FieldWrites {
        let defs = 0..self.hir.all_defs(o).len() as u32;
        let scans = defs.map(|d| self.scan_def_writes(DefId(d), o)).collect();
        let late = self.scan_all_late_writes(o);
        self.field_writes_of(scans, late, o)
    }

    /// `was`, of the program before, made that of the program at hand, in which only the
    /// definitions `again` may do something else: is it the same?
    pub(in crate::lower) fn field_writes_again(
        &mut self,
        was: &mut FieldWrites,
        again: &[DefId],
        o: Overview<'_>,
    ) -> bool {
        self.asking(|cx| cx.scan_field_writes_again(was, again, o))
    }

    fn scan_field_writes_again(
        &mut self,
        was: &mut FieldWrites,
        again: &[DefId],
        o: Overview<'_>,
    ) -> bool {
        let defs = self.hir.all_defs(o);
        let (mut other, mut ctors) = (false, false);
        was.scans.resize_with(defs.len(), Scan::default);
        for &d in again {
            let now = self.scan_def_writes(d, o);
            other |= was.scans[d.0 as usize] != now;
            ctors |= matches!(&defs[d.0 as usize], hir::Def::Fn(f)
                if ctor_this(f).is_some() || velt_sema::is_init_method(&f.name));
            was.scans[d.0 as usize] = now;
        }
        // What a constructor writes late depends on those of its base classes, and on the
        // initializers of its class that use `this`, which are methods it calls.
        let late = match ctors {
            true => Some(self.scan_all_late_writes(o)),
            false => None,
        };
        let late = late.filter(|late| *late != was.late);
        let same_late = late.is_none();
        if let Some(late) = late {
            was.late = late;
        }
        if other {
            let (scans, late) = (
                std::mem::take(&mut was.scans),
                std::mem::take(&mut was.late),
            );
            let now = self.field_writes_of(scans, late, o);
            let same = now == *was;
            *was = now;
            return same && same_late;
        }
        same_late
    }

    /// What the code of definition `d` does itself.
    fn scan_def_writes(&mut self, d: DefId, o: Overview<'_>) -> Scan {
        let mut s = Scan::default();
        match &self.hir.all_defs(o)[d.0 as usize] {
            hir::Def::Adt(a) => {
                for f in &a.fields {
                    f.default.iter().for_each(|e| self.scan_expr(e, &mut s));
                }
            }
            hir::Def::Global(g) => self.scan_expr(&g.init, &mut s),
            hir::Def::Fn(f) => {
                self.look_for_calls(f.span.file);
                s.ctor_this = ctor_this(f);
                s.named = loose::may_be_named(f);
                self.scan_block(&f.body.block, &mut s);
            }
            _ => {}
        }
        s
    }

    fn scan_all_late_writes(&mut self, o: Overview<'_>) -> LateWrites {
        let mut late = LateWrites::default();
        for (i, def) in self.hir.all_defs(o).iter().enumerate() {
            match def {
                hir::Def::Adt(a) => self.scan_late_inits(DefId(i as u32), a, &mut late),
                hir::Def::Fn(f) => self.scan_late_writes(f, &mut late),
                _ => {}
            }
        }
        late
    }

    /// The program's answer from what each definition does.
    fn field_writes_of(
        &mut self,
        scans: Vec<Scan>,
        late: LateWrites,
        o: Overview<'_>,
    ) -> FieldWrites {
        let hir = self.hir;
        let mut out = FieldWrites {
            late,
            ..FieldWrites::default()
        };
        let loose = loose::of_program(hir, &scans, o);
        for (s, loose) in scans.iter().zip(loose) {
            if loose {
                out.loose.add(s);
            }
            out.all.add(s);
        }
        out.scans = scans;
        out
    }
}
