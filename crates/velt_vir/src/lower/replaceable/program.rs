//! The scan of every body of the program for the fields it writes ([`FieldWrites`]).

use velt_sema::hir::{self, DefId, TyKind};

use super::{ctor_this, FieldWrites, Scan, Written};
use crate::lower::record::Overview;
use crate::lower::Cx;

impl Written {
    fn add(&mut self, s: &Scan) {
        // A name is copied the first time: most are written in many places.
        for c in &s.classes {
            if !self.classes.contains(c) {
                self.classes.insert(c.clone());
            }
        }
        let sets = [
            (&mut self.plain, &s.plain),
            (&mut self.names, &s.names),
            (&mut self.moved, &s.moved),
        ];
        for (set, names) in sets {
            for n in names {
                if !set.contains(n) {
                    set.insert(n.clone());
                }
            }
        }
        self.tuples |= s.tuples;
        self.keyed |= s.keyed;
    }
}

impl Cx<'_> {
    /// The writes to fields of the whole program: of every body, also what no code of it needs.
    pub(in crate::lower) fn scan_field_writes(&mut self, o: Overview<'_>) -> FieldWrites {
        self.asking(|cx| cx.scan_all_field_writes(o))
    }

    fn scan_all_field_writes(&mut self, o: Overview<'_>) -> FieldWrites {
        let mut out = FieldWrites::default();
        let hir = self.hir;
        // Of the definitions with code: most of a program's have none.
        let mut scans = Vec::new();
        for (i, def) in hir.all_defs(o).iter().enumerate() {
            let has_code = match def {
                hir::Def::Adt(a) => a.fields.iter().any(|f| f.default.is_some()),
                hir::Def::Global(_) => true,
                hir::Def::Fn(f) => !f.body.block.stmts.is_empty() || f.body.block.value.is_some(),
                _ => false,
            };
            if let hir::Def::Adt(a) = def {
                if let Some(TyKind::Adt(b, _)) = a.base.map(|t| self.raw_kind(t)) {
                    let sub = DefId(i as u32);
                    out.subclasses.entry(*b).or_default().push(sub);
                }
            }
            if !has_code {
                continue;
            }
            let mut s = Scan::default();
            match def {
                hir::Def::Adt(a) => {
                    for f in &a.fields {
                        f.default.iter().for_each(|e| self.scan_expr(e, &mut s));
                    }
                }
                hir::Def::Global(g) => self.scan_expr(&g.init, &mut s),
                hir::Def::Fn(f) => {
                    s.ctor_this = ctor_this(f);
                    self.scan_block(&f.body.block, &mut s);
                    self.scan_late_writes(f, &mut out.late);
                }
                _ => {}
            }
            scans.push((DefId(i as u32), s));
        }
        let loose = crate::lower::loose::of_program(hir, &scans, o);
        for (d, s) in scans {
            if loose[d.0 as usize] {
                out.loose.add(&s);
            }
            out.all.add(&s);
        }
        out
    }
}
