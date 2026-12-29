//! What each definition's own code writes ([`FieldWrites`], replaceable.rs): one scan of every
//! body, kept by definition, so that a reload of `velt dev` scans the bodies it edits alone
//! ([`Cx::field_writes_again`]). Most of a program's definitions have no code: all of std is there, and
//! what the program leaves of it only by its signature. These are not in it.

use rustc_hash::FxHashMap;
use velt_sema::hir::{self, DefId};

use super::ctor_writes::LateWrites;
use super::record::Overview;
use super::replaceable::{ctor_this, FieldWrites, Scan};
use super::{loose, Cx};

/// Does definition `d` have code that could write something?
fn has_code(d: &hir::Def) -> bool {
    match d {
        hir::Def::Adt(a) => {
            !a.inherited_inits.is_empty() || a.fields.iter().any(|f| f.default.is_some())
        }
        hir::Def::Global(_) => true,
        hir::Def::Fn(f) => !f.body.block.stmts.is_empty() || f.body.block.value.is_some(),
        _ => false,
    }
}

/// The writes of constructors late in their work are others.
pub(super) struct LateOnes;

impl Cx<'_> {
    /// The writes to fields of the whole program: of every body, also what no code of it needs.
    pub(super) fn scan_field_writes(&mut self, o: Overview<'_>) -> FieldWrites {
        self.asking(|cx| cx.scan_all_field_writes(o))
    }

    fn scan_all_field_writes(&mut self, o: Overview<'_>) -> FieldWrites {
        let defs = (0..self.hir.all_defs(o).len() as u32).map(DefId);
        let scans = defs.filter_map(|d| Some((d, self.scan_def_writes(d, o)?)));
        let scans = scans.collect();
        let late = self.scan_all_late_writes(o);
        self.field_writes_of(scans, late, o)
    }

    /// `was`, of the program before, made that of the program at hand, in which only the
    /// definitions `again` may do something else. What it was, where it is another.
    pub(super) fn field_writes_again(
        &mut self,
        was: &mut FieldWrites,
        again: &[DefId],
        o: Overview<'_>,
    ) -> Result<Option<FieldWrites>, LateOnes> {
        self.asking(|cx| cx.scan_field_writes_again(was, again, o))
    }

    fn scan_field_writes_again(
        &mut self,
        was: &mut FieldWrites,
        again: &[DefId],
        o: Overview<'_>,
    ) -> Result<Option<FieldWrites>, LateOnes> {
        let defs = self.hir.all_defs(o);
        let (mut other, mut ctors) = (false, false);
        for &d in again {
            let now = self.scan_def_writes(d, o);
            other |= was.scans.get(&d) != now.as_ref();
            ctors |= matches!(&defs[d.0 as usize], hir::Def::Fn(f)
                if ctor_this(f).is_some() || velt_sema::is_init_method(&f.name));
            match now {
                Some(now) => was.scans.insert(d, now),
                None => was.scans.remove(&d),
            };
        }
        // What a constructor writes late depends on those of its base classes, and on the
        // initializers of its class that use `this`, which are methods it calls.
        if ctors && self.scan_all_late_writes(o) != was.late {
            return Err(LateOnes);
        }
        if other {
            // The late writes are the ones there were (above): they stay in `was`, as the comparison
            // takes them in.
            let scans = std::mem::take(&mut was.scans);
            let now = self.field_writes_of(scans, was.late.clone(), o);
            let same = now == *was;
            let was = std::mem::replace(was, now);
            return Ok((!same).then_some(was));
        }
        Ok(None)
    }

    /// What the code of definition `d` does itself; `None` for one that has none.
    fn scan_def_writes(&mut self, d: DefId, o: Overview<'_>) -> Option<Scan> {
        let def = &self.hir.all_defs(o)[d.0 as usize];
        if !has_code(def) {
            return None;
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
                self.look_for_calls(f.span.file);
                s.ctor_this = ctor_this(f);
                s.named = loose::may_be_named(f);
                self.scan_block(&f.body.block, &mut s);
            }
            _ => {}
        }
        Some(s)
    }

    fn scan_all_late_writes(&mut self, o: Overview<'_>) -> LateWrites {
        let mut late = LateWrites::default();
        for (i, def) in self.hir.all_defs(o).iter().enumerate() {
            if !has_code(def) {
                continue;
            }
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
        scans: FxHashMap<DefId, Scan>,
        late: LateWrites,
        o: Overview<'_>,
    ) -> FieldWrites {
        let hir = self.hir;
        let mut out = FieldWrites {
            late,
            ..FieldWrites::default()
        };
        let loose = loose::of_program(hir, &scans, o);
        for (d, s) in &scans {
            if loose.contains(d) {
                out.loose.add(s);
            }
            out.all.add(s);
        }
        out.scans = scans;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lower::record::between;
    use crate::lower::whole::Whole;
    use crate::tests::std_src::check_src;

    /// A build after an edit asks this of the whole of std, most of it left out: only code is scanned.
    #[test]
    fn a_definition_without_code_is_not_scanned() {
        let hir = check_src(
            "class Box { v: number = 1; w: number; constructor() { this.w = 2; } empty(): void {} }
function main() { const b = new Box(); b.w = 3; b.empty(); }
",
        );
        let named = |name: &str| {
            let is = |d: &hir::Def| match d {
                hir::Def::Fn(f) => f.name == name,
                hir::Def::Adt(a) => a.name == name,
                _ => false,
            };
            DefId(hir.defs.iter().position(is).expect(name) as u32)
        };
        let mut cx = Cx::new(Whole::new(&hir), hir.types.clone(), Default::default());
        let scans = cx.scan_field_writes(between()).scans;
        for with_code in ["main", "Box", "Box.constructor"] {
            assert!(scans.contains_key(&named(with_code)), "{with_code}");
        }
        assert!(!scans.contains_key(&named("Box.empty")));
        let code = |d: &&hir::Def| match d {
            hir::Def::Fn(f) => !f.body.block.stmts.is_empty() || f.body.block.value.is_some(),
            _ => false,
        };
        let fns = |d: &&DefId| matches!(hir.def(**d), hir::Def::Fn(_));
        assert_eq!(
            scans.keys().filter(fns).count(),
            hir.defs.iter().filter(code).count()
        );
    }
}
