//! The own enumerable properties of an instance of `Error` or a class that extends it, as
//! JavaScript has them (#3697): not `message`, which `Error`'s constructor defines as not
//! enumerable, unless a class gives it an initializer (`message = "…"`, a class field); and `name`
//! once a class or the program has set it, which adds a property to the instance where
//! `Error.prototype.name` is read before. `Object.keys`, `for...in`, `JSON.stringify` and the
//! entries `velt/reflect` lists go by these.
//!
//! The prelude's `Error` keeps the name in `#name` and whether it was set in `#named`
//! (std/prelude/errors.velt). An initializer `name = "AppError"` stores `#name` alone
//! (`AdtDef::inherited_inits`): the instances of such a class always have it.
//!
//! `name` is listed where the first class that sets it adds it: at its initializer among the
//! class's fields, after them for a constructor's `this.name = …`, and after every field when only
//! other code sets it.

use velt_sema::hir::{self, DefId, TyId};

use super::{Cx, FnLower};
use crate::vir::{Operand, Place};

const MESSAGE: &str = "message";
const NAME: &str = "#name";
const NAMED: &str = "#named";

impl Cx<'_> {
    /// The fields of error class `d` that are its instances' own enumerable properties, in the
    /// order they are added; `#name` stands for `name`. `None` for any other type.
    pub(super) fn error_keys(&mut self, d: DefId) -> Option<Vec<u32>> {
        let error = self.prelude_error()?;
        if d != error && !self.extends(d, error) {
            return None;
        }
        let mut chain = vec![d];
        while let Some(b) =
            (chain.last().filter(|&&c| c != error)).and_then(|&c| self.class_base(c))
        {
            chain.push(b);
        }
        chain.reverse();
        let field = |cx: &Self, name: &str| {
            let fields = &cx.adt_def(error).fields;
            fields.iter().position(|f| f.name == name).map(|i| i as u32)
        };
        let (message, name) = (field(self, MESSAGE)?, field(self, NAME)?);
        let inits: Vec<(u32, u32, u32)> = (self.adt_def(d).inherited_inits.iter())
            .filter(|i| i.field == message || i.field == name)
            .map(|i| (i.depth, i.at, i.field))
            .collect();
        let mut out: Vec<u32> = vec![];
        for (depth, pair) in chain.windows(2).enumerate() {
            let (from, to) = (
                self.adt_def(pair[0]).fields.len() as u32,
                self.adt_def(pair[1]).fields.len() as u32,
            );
            for i in from..=to {
                let here = |&&(d, at, _): &&(u32, u32, u32)| d == depth as u32 + 1 && at == i;
                for &(_, _, f) in inits.iter().filter(here) {
                    if !out.contains(&f) {
                        out.push(f);
                    }
                }
                if i < to {
                    out.push(i);
                }
            }
            if !out.contains(&name) && self.ctor_sets_name(pair[1]) {
                out.push(name);
            }
        }
        if !out.contains(&name) {
            out.push(name);
        }
        Some(out)
    }

    /// Does the constructor of class `d` assign `name` (`this.name = …`, `Error`'s accessor)?
    fn ctor_sets_name(&mut self, d: DefId) -> bool {
        let Some(ctor) = self.adt_def(d).ctor else {
            return false;
        };
        let Some(error) = self.prelude_error() else {
            return false;
        };
        let program = self.hir;
        let hir::Def::Fn(f) = program.def(ctor) else {
            return false;
        };
        let setter = format!("{}.set name", self.adt_def(error).name);
        let table = &self.adt_def(error).vtable;
        let mut found = false;
        super::module_state::walk_block_all(&f.body.block, &mut |e| {
            let hir::ExprKind::Call { callee, args } = &e.kind else {
                return;
            };
            let to = match callee {
                hir::Callee::Def(to, _) => Some(*to),
                hir::Callee::Virtual { slot } => table.get(*slot as usize).copied(),
                _ => None,
            };
            found |= args.len() == 2
                && to.is_some_and(
                    |to| matches!(program.def(to), hir::Def::Fn(f) if f.name == setter),
                );
        });
        found
    }

    /// Is field `f` of error class `d` the `#name` that stands for its own `name`
    /// ([`Self::error_keys`])?
    pub(super) fn is_error_name(&mut self, d: DefId, f: u32) -> bool {
        self.adt_def(d).fields[f as usize].name == NAME
            && (self.prelude_error()).is_some_and(|e| {
                (d == e || self.extends(d, e)) && (f as usize) < self.adt_def(e).fields.len()
            })
    }
}

impl FnLower<'_, '_> {
    /// Whether the error at `vp` (of type `ty`, class `d`) has its own `name`; `None` when every
    /// instance of its class has.
    pub(super) fn error_named(&mut self, vp: &Place, ty: TyId, d: DefId) -> Option<Operand> {
        let a = self.cx.adt_def(d);
        let at = |name: &str| a.fields.iter().position(|f| f.name == name);
        let (name, named) = (at(NAME)? as u32, at(NAMED)? as u32);
        if a.inherited_inits.iter().any(|i| i.field == name) {
            return None;
        }
        let fp = self.field_place(vp, ty, named);
        Some(Operand::Copy(fp))
    }
}
