//! Union names show a function type written without `throws` as written, its error type left
//! out (`crate::display`), with or without error-set variables (`throws::vars`): a check
//! without them shows the type it resolves to with its inferred set so (`Types::inferred_fns`),
//! and a check with them the solved form of the type with variables. A union def is named when
//! it is first interned, which may be before such a type is known to be one, so the union defs
//! whose members show one are named again once every body is checked
//! ([`Ctx::name_unions_as_written`]): their names (which lowering names layouts by) do not
//! depend on the order types were met in.

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// A function type written without `throws` is shown as written, with or without
    /// variables: the type it resolves to with its inferred set (`Types::inferred_fns`), and
    /// the solved form of one with variables (`solved`, [`Ctx::solved_types`]). A union def is
    /// named when it is first interned, which may be before such a type is known to be one
    /// (the same type written with its `throws`, in a signature collected before the site): the
    /// union defs whose members hold one are named again once every body is checked, so their
    /// names do not depend on that order.
    pub(crate) fn name_unions_as_written(&mut self, solved: &[(TyId, TyId)]) {
        for &(t, s) in solved {
            if t != s && self.shown_as_written(t) {
                self.ty.inferred_fns.insert(s);
            }
        }
        // An anonymous object type's fields with variables are their solved types, as erasing
        // makes them (`crate::readonly::erase`): it is shown by them, as the unions holding it.
        // The types of the modules the program has (`lazy_std::defs_of`: by units, std's unit
        // holds every module, and reading a definition decodes it).
        for i in crate::body::lazy_std::defs_of(self, crate::units::kind::ADT) {
            let d = crate::hir::DefId(i as u32);
            let Some(a) = self.adt(d).filter(|a| a.kind == crate::hir::AdtKind::Anon) else {
                continue;
            };
            if solved.is_empty() || !a.generics.names.is_empty() {
                continue;
            }
            let tys: Vec<(TyId, TyId)> = a.fields.iter().map(|f| (f.ty, f.declared)).collect();
            if !tys
                .iter()
                .any(|&(t, w)| self.mentions_err_var(t) || self.mentions_err_var(w))
            {
                continue;
            }
            let tys: Vec<(TyId, TyId)> = (tys.into_iter())
                .map(|(t, w)| (self.solved_type(t), self.solved_type(w)))
                .collect();
            if let DefInfo::Adt(a) = &mut self.info[i] {
                for (f, (t, w)) in a.fields.iter_mut().zip(tys) {
                    f.ty = t;
                    f.declared = w;
                }
            }
        }
        if self.ty.inferred_fns.is_empty() {
            return;
        }
        let marked = self.ty.inferred_fns.clone();
        // The unions of the modules the program has (`lazy_std::defs_of`).
        for i in crate::body::lazy_std::defs_of(self, crate::units::kind::ENUM) {
            let d = crate::hir::DefId(i as u32);
            let Some(e) = self
                .enum_info(d)
                .filter(|e| e.is_union && e.generics.names.is_empty())
            else {
                continue;
            };
            let payloads: Vec<TyId> = (e.variants.iter())
                .filter_map(|v| v.payload.first().copied())
                .collect();
            if payloads.len() != e.variants.len()
                || !payloads.iter().any(|p| self.holds_any(*p, &marked))
            {
                continue;
            }
            // A union named by its alias (`type Tree = …`) keeps that name; its variants are
            // named again.
            let shown: Vec<&str> = e.variants.iter().map(|v| v.name.as_str()).collect();
            let named =
                (e.name != shown.join(" | ")).then(|| (e.name.clone(), e.qual_name.clone()));
            let names = self.distinct_names(&payloads);
            let DefInfo::Enum(e) = &mut self.info[i] else {
                continue;
            };
            for (v, n) in e.variants.iter_mut().zip(&names) {
                v.name.clone_from(n);
            }
            let (name, qual) = named.unwrap_or_else(|| (names.join(" | "), names.join(" | ")));
            e.name = name;
            e.qual_name = qual;
            let (name, names): (String, Vec<String>) = (
                e.qual_name.clone(),
                e.variants.iter().map(|v| v.name.clone()).collect(),
            );
            if let Some(Some(crate::hir::Def::Enum(h))) = self.defs.get_mut(i) {
                for (v, n) in h.variants.iter_mut().zip(names) {
                    v.name = n;
                }
                h.name = name;
            }
        }
    }

    /// The names of a union's members `ts`: each as shown, but members that would be shown
    /// alike (`(i64) => i64` for two function types that throw different sets) are shown with
    /// their error types (solved), so the union's variants keep distinct names.
    fn distinct_names(&mut self, ts: &[TyId]) -> Vec<String> {
        let mut names: Vec<String> = ts.iter().map(|t| self.display(*t)).collect();
        let alike: Vec<usize> = (0..names.len())
            .filter(|&i| names.iter().filter(|n| **n == names[i]).count() > 1)
            .collect();
        if !alike.is_empty() {
            let shown = std::mem::take(&mut self.ty.inferred_fns);
            for i in alike {
                // With variables, the solved type: one with them shows them as nothing.
                let t = self.solved_type(ts[i]);
                names[i] = self.display(t);
            }
            self.ty.inferred_fns = shown;
        }
        names
    }

    /// Debug builds (the goldens) check what [`Ctx::distinct_names`] promises: no union lowering
    /// sees has two members named alike that are one function type but for what they throw or
    /// reject with. Other members may share a name (two classes `Foo` of different modules, and
    /// function types over them), which are different types.
    pub(crate) fn debug_distinct_variants(&mut self) {
        if !cfg!(debug_assertions) {
            return;
        }
        let mut unions = vec![];
        for (i, d) in self.defs.iter().enumerate() {
            let Some(crate::hir::Def::Enum(h)) = d else {
                continue;
            };
            let d = crate::hir::DefId(i as u32);
            // A union with variables is replaced by its solved form (`crate::union_layouts`).
            if self.enum_info(d).is_some_and(|e| e.is_union) && !self.replaced_unions.contains(&d) {
                let vs: Vec<(String, Option<TyId>)> = (h.variants.iter())
                    .map(|v| (v.name.clone(), v.payload.first().copied()))
                    .collect();
                unions.push((h.name.clone(), vs));
            }
        }
        for (name, vs) in unions {
            let plain: Vec<Option<TyId>> = vs
                .iter()
                .map(|(_, t)| t.and_then(|t| self.without_errors(t)))
                .collect();
            for j in 0..vs.len() {
                for k in 0..j {
                    let alike = vs[j].0 == vs[k].0 && plain[j].is_some() && plain[j] == plain[k];
                    assert!(
                        !alike,
                        "ICE: union `{name}` has two variants named `{}` that differ only in their errors",
                        vs[j].0
                    );
                }
            }
        }
    }

    /// Function type `t` without what it throws or its promise rejects with (`None` for another
    /// type).
    fn without_errors(&mut self, t: TyId) -> Option<TyId> {
        let TyKind::FnPtr {
            params, ret, rest, ..
        } = self.ty.kind(t).clone()
        else {
            return None;
        };
        let ret = match self.ty.kind(ret).clone() {
            TyKind::Promise(v, _) => self.ty.promise(v),
            _ => ret,
        };
        let never = self.ty.never;
        Some(self.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws: never,
            rest,
        }))
    }

    /// Is function type `t` shown as written, without its error type (`crate::display`)?
    fn shown_as_written(&self, t: TyId) -> bool {
        let TyKind::FnPtr { ret, throws, .. } = self.ty.kind(t) else {
            return false;
        };
        // The variable of a call site (a function type returning a promise or a generator,
        // `fn_types::call_site`) is no error type written: such a type is shown as its promise
        // or generator is.
        self.ty.inferred_fns.contains(&t)
            || (self.only_err_vars(*throws) && self.call_var_site(t).is_none())
            || matches!(self.ty.kind(*ret), TyKind::Promise(_, e) if self.only_err_vars(*e))
    }

    /// Does `t` show one of `tys` (itself, in its component types, or in the fields of an
    /// anonymous object type, which is shown by them)?
    fn holds_any(&self, t: TyId, tys: &rustc_hash::FxHashSet<TyId>) -> bool {
        let mut seen = rustc_hash::FxHashSet::default();
        let mut stack = vec![t];
        while let Some(t) = stack.pop() {
            if tys.contains(&t) {
                return true;
            }
            if !seen.insert(t) {
                continue;
            }
            let k = self.ty.kind(t);
            stack.extend(crate::types::children(k));
            if let TyKind::Adt(d, _) = k {
                if let Some(a) = self.adt(*d).filter(|a| a.kind == crate::hir::AdtKind::Anon) {
                    stack.extend(a.fields.iter().flat_map(|f| [f.ty, f.declared]));
                }
            }
        }
        false
    }
}
