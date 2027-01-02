//! Which objects a value may reach, told by its type: whether two values one spawned call gives its
//! task may reach the same one (spawn_args.rs), so that they have to be copied as one. Where they
//! can't, as a receiver and an argument mostly can't, each is copied by itself, without the
//! transfer map (some hundred instructions a call).

use rustc_hash::FxHashSet;

use velt_sema::hir::{self, AdtKind, DefId, TyId, TyKind};

use super::boxing::ShareKind;
use super::Cx;
use crate::vir::Ty;

/// The types of the objects a value may reach.
pub(super) enum Reach {
    /// It is a function value: what its environment holds, which may be nothing.
    Function,
    /// Any object of the program.
    Any,
    Of {
        /// The object the value itself is, where it is one behind a pointer.
        itself: Objects,
        /// Those in it.
        within: Objects,
    },
}

/// Types of objects.
#[derive(Default)]
pub(super) struct Objects {
    /// Classes, each by the root of its hierarchy: an object is of one of them by any type.
    classes: FxHashSet<DefId>,
    others: FxHashSet<TyId>,
}

/// Whether two values may reach one object.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Meets {
    No,
    /// Only by being the same object, which their pointers tell.
    IfSame,
    Perhaps,
}

impl Objects {
    fn meets(&self, other: &Objects) -> bool {
        !self.classes.is_disjoint(&other.classes) || !self.others.is_disjoint(&other.others)
    }

    fn is_empty(&self) -> bool {
        self.classes.is_empty() && self.others.is_empty()
    }
}

impl Reach {
    /// May a value of each reach the same object? A function value isn't told here.
    pub(super) fn meets(&self, other: &Reach) -> Meets {
        let yes = |b| match b {
            true => Meets::Perhaps,
            false => Meets::No,
        };
        match (self, other) {
            (Reach::Function, _) | (_, Reach::Function) => Meets::No,
            (Reach::Any, x) | (x, Reach::Any) => yes(x.some()),
            (
                Reach::Of { itself, within },
                Reach::Of {
                    itself: i,
                    within: w,
                },
            ) => match itself.meets(w) || within.meets(i) || within.meets(w) {
                true => Meets::Perhaps,
                false if itself.meets(i) => Meets::IfSame,
                false => Meets::No,
            },
        }
    }

    /// May it reach an object at all?
    pub(super) fn some(&self) -> bool {
        match self {
            Reach::Of { itself, within } => !itself.is_empty() || !within.is_empty(),
            _ => true,
        }
    }
}

impl super::FnLower<'_, '_> {
    /// In `velt_main`, before a program on the executor runs: says when module state can hold a
    /// promise (std's `schedModulePromises`).
    pub(super) fn state_promises(&mut self) {
        if self.cx.state_reaches_promise() {
            super::hook_calls::sched_module_promises(self).emit(self);
        }
    }
}

impl Cx<'_> {
    /// Can a module-level `let` or `const` of the program lead to a promise? (Std's own hold none of
    /// the program's.)
    fn state_reaches_promise(&mut self) -> bool {
        let slots = self.hir.module_state().map(|m| m.slots.clone());
        let types = slots.unwrap_or_default().into_iter().filter_map(|d| {
            let hir::Def::Global(g) = self.hir.def(d) else {
                return None;
            };
            (!g.name.starts_with("std/")).then_some(g.ty)
        });
        let types: Vec<TyId> = types.collect();
        let types = types.into_iter().map(|t| self.canon(t)).collect();
        self.reaches_promise(types)
    }

    /// May a value of one of the types `left` lead to a promise?
    pub(super) fn reaches_promise(&mut self, all: Vec<TyId>) -> bool {
        self.leads_to_promise(all, true)
    }

    /// [`Self::reaches_promise`]; `fns`: also through a function value, whose type doesn't tell what
    /// it captured.
    fn leads_to_promise(&mut self, mut left: Vec<TyId>, fns: bool) -> bool {
        let mut seen = FxHashSet::default();
        while let Some(t) = left.pop() {
            if !seen.insert(t) {
                continue;
            }
            if self.is_dynamic(t) {
                return true;
            }
            match self.kind(t) {
                // (A generic closure's captures, asked about for the whole program.)
                TyKind::Promise(..) | TyKind::Param(_) => return true,
                TyKind::Closure(d) => {
                    let captured: Vec<TyId> = self.captured_tys(d).collect();
                    for t in captured {
                        left.push(self.canon(t));
                    }
                }
                TyKind::FnPtr { .. } if fns && self.captures_promise() => return true,
                TyKind::Dyn(d, _) => match self.implementor_tys(d) {
                    Some(tys) => left.extend(tys),
                    None => return true,
                },
                TyKind::Array(e) | TyKind::Shared(e) => left.push(e),
                TyKind::Adt(d, _) => {
                    if self.is_class(t) && self.has_subclasses(d) {
                        match self.subclass_tys(d) {
                            Some(tys) => left.extend(tys),
                            None => return true,
                        }
                    }
                    left.extend(self.part_types(t));
                }
                _ => left.extend(self.part_types(t)),
            }
        }
        false
    }

    fn captured_tys(&self, closure: DefId) -> impl Iterator<Item = TyId> + '_ {
        let f = self.fn_def(closure);
        (f.captures.iter()).map(|c| f.body.locals[c.inner.0 as usize].ty)
    }

    /// Does a closure of the program capture what may lead to a promise, not told by a function
    /// value's type?
    fn captures_promise(&mut self) -> bool {
        super::record::answer("captures_promise", (), |o| {
            if self.promise_captured.is_none() {
                self.promise_captured = Some(self.find_captures_promise(o));
            }
            self.promise_captured == Some(true)
        })
    }

    fn find_captures_promise(&mut self, o: super::record::Overview<'_>) -> bool {
        let mut all = vec![];
        for (i, def) in self.hir.all_defs(o).iter().enumerate() {
            // (Not std's own, which it gives to no `spawn` of the program's.)
            if matches!(def, hir::Def::Fn(f) if !f.captures.is_empty() && !f.name.starts_with("std/"))
            {
                all.extend(self.captured_tys(DefId(i as u32)));
            }
        }
        // What a function value among them captured is in the list itself.
        self.leads_to_promise(all, false)
    }

    pub(super) fn reached_objects(&mut self, t: TyId) -> Reach {
        if matches!(self.kind(t), TyKind::Closure(_) | TyKind::FnPtr { .. }) {
            return Reach::Function;
        }
        // A typed proxy stands for an object of its type and holds another, and a handler.
        if self.has_proxies() {
            return Reach::Any;
        }
        let (mut itself, mut within) = (Objects::default(), Objects::default());
        // The types the value may be of, and those of what is in it.
        let (mut seen, mut own, mut parts) = (FxHashSet::default(), vec![t], vec![]);
        while let Some(t) = own.pop() {
            let t = self.canon(t);
            if !seen.insert(t) {
                continue;
            }
            match self.kind(t) {
                TyKind::Option(e, _) => own.push(e),
                TyKind::Dyn(d, _) if !self.is_dynamic(t) => match self.implementor_tys(d) {
                    Some(tys) => own.extend(tys),
                    // What a generic implementor holds depends on its arguments.
                    None => return Reach::Any,
                },
                TyKind::Adt(d, _) if self.is_class(t) && self.has_subclasses(d) => {
                    match self.subclass_tys(d) {
                        Some(tys) => own.extend(tys),
                        None => return Reach::Any,
                    }
                    if !self.objects_of(t, &mut itself, &mut parts) {
                        return Reach::Any;
                    }
                }
                _ => {
                    if !self.objects_of(t, &mut itself, &mut parts) {
                        return Reach::Any;
                    }
                }
            }
        }
        // Not behind a pointer of its own: its parts are all there is to tell.
        let pointer = match self.kind(t) {
            TyKind::Dyn(..) => true,
            _ => self.ty(t) == Ty::Ptr,
        };
        if !pointer {
            within = std::mem::take(&mut itself);
        }
        let mut seen = FxHashSet::default();
        while let Some(t) = parts.pop() {
            let t = self.canon(t);
            if !seen.insert(t) {
                continue;
            }
            match self.kind(t) {
                TyKind::Dyn(d, _) if !self.is_dynamic(t) => match self.implementor_tys(d) {
                    Some(tys) => parts.extend(tys),
                    None => return Reach::Any,
                },
                TyKind::Adt(d, _) if self.is_class(t) && self.has_subclasses(d) => {
                    match self.subclass_tys(d) {
                        Some(tys) => parts.extend(tys),
                        None => return Reach::Any,
                    }
                }
                _ => {}
            }
            let interface = matches!(self.kind(t), TyKind::Dyn(..)) && !self.is_dynamic(t);
            if !interface && !self.objects_of(t, &mut within, &mut parts) {
                return Reach::Any;
            }
        }
        Reach::Of { itself, within }
    }

    /// Adds `t`, no interface, to `out` where it is an object's type, and what a value of it holds to
    /// `parts`; false where that may be anything.
    fn objects_of(&mut self, t: TyId, out: &mut Objects, parts: &mut Vec<TyId>) -> bool {
        if self.is_dynamic(t) {
            return false;
        }
        // The keys a program adds through an `any`.
        parts.extend(self.extras_part(t));
        match self.kind(t) {
            TyKind::Closure(_) | TyKind::FnPtr { .. } | TyKind::Param(_) => return false,
            TyKind::Adt(d, _) if self.is_class(t) => {
                out.classes.insert(self.class_root(d));
                parts.extend(self.adt_field_tys(t));
            }
            // One object for every task, never copied.
            TyKind::Shared(_) => {}
            TyKind::Promise(r, e) => parts.extend([r, e]),
            TyKind::Map(k, v) => {
                out.others.insert(t);
                parts.extend([k, v]);
            }
            TyKind::Option(e, _) => parts.push(e),
            TyKind::Array(e) => {
                out.others.insert(t);
                parts.push(e);
            }
            k => {
                let object = match k {
                    TyKind::Tuple(_) => true,
                    TyKind::Adt(d, _) => matches!(self.hir.def(d), hir::Def::Adt(a)
                        if a.kind != AdtKind::Class),
                    _ => false,
                };
                if object && self.share_kind(t) != ShareKind::Plain {
                    out.others.insert(t);
                }
                parts.extend(self.part_types(t));
            }
        }
        true
    }
}
