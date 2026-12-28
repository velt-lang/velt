//! What the program's own code does that a view could tell from a copy: its writes to fields, by their
//! names, and the types it converts to `any` ([`super`]'s module docs).

use rustc_hash::{FxHashMap, FxHashSet};

use super::writes;
use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Def, Expr, ExprKind as E, LocalDef, TyId};
use crate::units::asked::Question;
use crate::visit_ref as visit;

/// A write to a field of an object type, or to an interface's member of that name (no type).
pub(super) struct Write {
    pub at: Option<TyId>,
    /// Empty: a key known only at run time, which may name any field.
    pub name: String,
    /// The type of the value stored, out of the option or the union it is wrapped in; `None`
    /// where it isn't known.
    pub value: Option<TyId>,
    /// `delete o.f`.
    pub delete: bool,
}

/// What the program's own code does that a view could tell from a copy.
#[derive(Default)]
pub(super) struct Uses {
    pub writes: Vec<Write>,
    /// Where those to a field of each name are among them.
    named: FxHashMap<String, Vec<usize>>,
    /// The names of the fields written through `any` (empty: any name).
    pub dynamic: Vec<String>,
    /// The names of all the fields written, whatever the type of the object is there: those above and
    /// those of a class's instance or an object with methods, whose own field always holds the value.
    pub names: FxHashSet<String>,
    /// The types converted to `any`.
    pub to_any: Vec<TyId>,
    /// Those of the values that stay one: not cast, compared or printed where they become it.
    pub placed: Vec<TyId>,
}

impl Uses {
    /// The writes that may be to a field `name`.
    pub(super) fn writes_of<'u>(&'u self, name: &str) -> impl Iterator<Item = &'u Write> {
        let (unknown, own) = (self.named.get(""), self.named.get(name));
        let at = unknown.into_iter().chain(own).flatten();
        at.map(|&i| &self.writes[i])
    }

    /// The writes as the look for unseen objects takes them (`Ctx::casts_unseen`).
    pub(super) fn by_name(&self) -> Vec<(Option<TyId>, String)> {
        let written = self.writes.iter().map(|w| (w.at, w.name.clone()));
        let dynamic = self.dynamic.iter().map(|n| (None, n.clone()));
        written.chain(dynamic).collect()
    }

    /// Does the program write a field `name` of any object, or one it knows no name of?
    pub(super) fn names(&self, name: &str) -> bool {
        self.names.contains("") || self.names.contains(name)
    }
}

impl Ctx<'_> {
    /// What the program's own code does (module docs).
    pub(super) fn view_uses(&mut self) -> Uses {
        let mut out = Uses::default();
        if self.object_impls.views.writes.iter().any(|w| w.2) {
            // The setters made for an implementation convert a value through an `any` nothing sees.
            let setters = self.object_impls.assign_setters.clone();
            out.to_any = crate::any_iface_sites::held_types_but(self, &setters);
        }
        // The writes that fill a spread's new object (`spread_posts.rs`): no view is it.
        let mut fresh: FxHashSet<(Option<TyId>, String)> = FxHashSet::default();
        let mut spent: FxHashSet<*const Expr> = FxHashSet::default();
        let mut scan = |e: &Expr, locals: &[LocalDef]| {
            // The outermost comes first.
            spent.extend(writes::spent_dynamics(e).map(|x| x as *const Expr));
            if let E::ToDyn { expr, .. } = &e.kind {
                if !spent.contains(&(e as *const Expr)) && !out.placed.contains(&expr.ty) {
                    out.placed.push(expr.ty);
                }
            }
            match self.field_write(e, locals) {
                Some(Ok(w)) => {
                    out.names.insert(w.name.clone());
                    if w.at.is_none_or(|t| self.is_object_type(t)) {
                        out.writes.push(w);
                    }
                }
                Some(Err(w)) => {
                    fresh.insert((w.at, w.name));
                }
                None => {}
            }
        };
        // None of std's unit: reading a definition of it decodes it.
        for d in self.defs_past_std_unit(Question::Pass) {
            if std_def(self, d) {
                continue;
            }
            match self.defs.get(d.0 as usize).and_then(|d| d.as_ref()) {
                Some(Def::Fn(f)) => visit::exprs(&f.body.block, &mut |e| scan(e, &f.body.locals)),
                Some(Def::Global(g)) => visit::exprs_in(&g.init, &mut |e| scan(e, &[])),
                _ => {}
            }
        }
        for d in self.defs_past_std_unit(Question::Pass) {
            if std_def(self, d) {
                continue;
            }
            match &self.info[d.0 as usize] {
                DefInfo::Global(g) => {
                    if let Some(init) = &g.init {
                        visit::exprs_in(init, &mut |e| scan(e, &[]));
                    }
                }
                DefInfo::Adt(a) => {
                    for e in a.fields.iter().filter_map(|f| f.default.as_ref()) {
                        visit::exprs_in(e, &mut |e| scan(e, &[]));
                    }
                }
                _ => {}
            }
        }
        let mut known: FxHashSet<String> = out.writes.iter().map(|w| w.name.clone()).collect();
        for (at, name, dynamic) in &self.object_impls.views.writes {
            if *dynamic || !fresh.contains(&(*at, name.clone())) {
                out.names.insert(name.clone());
            }
            if *dynamic {
                if !out.dynamic.contains(name) {
                    out.dynamic.push(name.clone());
                }
            } else if !fresh.contains(&(*at, name.clone())) && known.insert(name.clone()) {
                // Noted as a write, in a form the scan doesn't read.
                out.writes.push(Write {
                    at: *at,
                    name: name.clone(),
                    value: None,
                    delete: false,
                });
            }
        }
        for (i, w) in out.writes.iter().enumerate() {
            match out.named.get_mut(&w.name) {
                Some(at) => at.push(i),
                None => _ = out.named.insert(w.name.clone(), vec![i]),
            }
        }
        out
    }
}
