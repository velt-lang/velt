//! What each definition's own code writes ([`FieldWrites`], replaceable.rs): one scan of every
//! body, kept by definition, so that a reload of `velt dev` scans the bodies it edits alone
//! ([`Cx::field_writes_again`]).

use velt_sema::hir::{self, DefId};

use super::ctor_writes::LateWrites;
use super::replaceable::{ctor_this, FieldWrites, Scan};
use super::{loose, Cx};

impl Cx<'_> {
    /// The writes to fields of the whole program: of every body, also what no code of it needs.
    pub(super) fn scan_field_writes(&mut self) -> FieldWrites {
        self.asking(Self::scan_all_field_writes)
    }

    fn scan_all_field_writes(&mut self) -> FieldWrites {
        let defs = 0..self.hir.all_defs().len() as u32;
        let scans = defs.map(|d| self.scan_def_writes(DefId(d))).collect();
        let late = self.scan_all_late_writes();
        self.field_writes_of(scans, late)
    }

    /// `was`, of the program before, made that of the program at hand, in which only the
    /// definitions `again` may do something else: is it the same? If not, `was` is not to be used.
    pub(super) fn field_writes_again(&mut self, was: &mut FieldWrites, again: &[DefId]) -> bool {
        self.asking(|cx| cx.scan_field_writes_again(was, again))
    }

    fn scan_field_writes_again(&mut self, was: &mut FieldWrites, again: &[DefId]) -> bool {
        let defs = self.hir.all_defs();
        let (mut other, mut ctors) = (false, false);
        was.scans.resize_with(defs.len(), Scan::default);
        for &d in again {
            let now = self.scan_def_writes(d);
            other |= was.scans[d.0 as usize] != now;
            ctors |= matches!(&defs[d.0 as usize], hir::Def::Fn(f)
                if ctor_this(f).is_some() || velt_sema::is_init_method(&f.name));
            was.scans[d.0 as usize] = now;
        }
        // What a constructor writes late depends on those of its base classes, and on the
        // initializers of its class that use `this`, which are methods it calls.
        if ctors && self.scan_all_late_writes() != was.late {
            return false;
        }
        if other {
            let (scans, late) = (
                std::mem::take(&mut was.scans),
                std::mem::take(&mut was.late),
            );
            let now = self.field_writes_of(scans, late);
            let same = now == *was;
            *was = now;
            return same;
        }
        true
    }

    /// What the code of definition `d` does itself.
    fn scan_def_writes(&mut self, d: DefId) -> Scan {
        let mut s = Scan::default();
        match &self.hir.all_defs()[d.0 as usize] {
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

    fn scan_all_late_writes(&mut self) -> LateWrites {
        let mut late = LateWrites::default();
        for (i, def) in self.hir.all_defs().iter().enumerate() {
            match def {
                hir::Def::Adt(a) => self.scan_late_inits(DefId(i as u32), a, &mut late),
                hir::Def::Fn(f) => self.scan_late_writes(f, &mut late),
                _ => {}
            }
        }
        late
    }

    /// The program's answer from what each definition does.
    fn field_writes_of(&mut self, scans: Vec<Scan>, late: LateWrites) -> FieldWrites {
        let hir = self.hir;
        let mut out = FieldWrites {
            late,
            ..FieldWrites::default()
        };
        let loose = loose::of_program(hir, &scans);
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
