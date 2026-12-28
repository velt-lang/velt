//! What the check of a body makes that no other body has, for a kept check that checks the body
//! again (`recheck::forget_all`): the same code gets the same, by number. That is the class, methods
//! and implementation of an object literal that implements an interface (`expr/iface_object.rs`),
//! the interface of its own a literal with accessors has (`expr/literal_iface.rs`), the
//! requirement of a conversion that each instantiation decides (`TyOp::Convert`), and the adapters
//! and the functions listing an object's keys the body was the first to need (`expr/iface_adapt.rs`,
//! `expr/kept_lists.rs`). New ones would come between the
//! definitions and types the bodies' check made and those the passes after it make, which would all
//! get other numbers than in the running version: nothing it was lowered to could be used again
//! (dev-warm-front-end.md step 3).

use rustc_hash::FxHashMap;
use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::{DefInfo, FieldInfo, FnInfo, IfaceInfo, IfaceMethod};
use crate::hir::{AdtKind, DefId, ImplDef, PassMode, TyId, TyKind, TyOp};

/// The class of a literal in a body that is checked again, and its implementation.
#[derive(Clone, Copy)]
struct Made {
    def: DefId,
    impl_index: u32,
}

/// The classes of the literals of the bodies being checked again, and what the literal being made
/// takes of one.
#[derive(Clone, Default)]
pub(crate) struct MadeAgain {
    /// In the order they were made.
    left: Vec<Made>,
    /// The adapters (`expr/iface_adapt.rs`) the bodies made, being the first to need them. Other
    /// bodies use them too: they are made again where they are, with the place of the new use.
    adapters: Vec<Made>,
    /// How many definitions there were after the first check of each body checked again.
    pub(super) ends: FxHashMap<DefId, usize>,
    taken: Taken,
    /// The interfaces of literals' own, and those given out with the methods they had, until the
    /// literal's are known ([`Ctx::own_iface_made`]).
    ifaces: Vec<DefId>,
    due: Vec<(DefId, Vec<Method>)>,
    /// The requirements of conversions (`TyOp::Convert`).
    converts: Vec<TyId>,
    /// The function types that a conversion in the bodies was the first to need a function for
    /// (`expr/dynamic_fn_views.rs`), which carries that conversion's place.
    views: Vec<TyId>,
    /// Those of them found again: a further conversion to one in the bodies is not the first.
    views_found: Vec<TyId>,
    /// How many function types waited for theirs when the first check of each body checked again
    /// began.
    pub(super) views_before: FxHashMap<DefId, usize>,
    /// The functions listing an object's keys (`expr/kept_lists.rs`) the bodies were the first to
    /// need: those made again where they are (one that isn't is no longer called by them; where
    /// another body calls it, the edit is refused, `once_done::no_orphans`), and those that stay as
    /// they are, written by now.
    lists: Vec<DefId>,
    written_lists: Vec<DefId>,
    /// Why the bodies can't be checked again here: an interface came out other than it was.
    refused: Option<String>,
}

impl MadeAgain {
    /// The bodies can't be checked again here: `why`.
    pub(super) fn refuse(&mut self, why: String) {
        self.refused.get_or_insert(why);
    }
}

impl Ctx<'_> {
    /// Why the bodies can't be checked again here, if their check found that.
    pub(crate) fn recheck_refused(&mut self) -> Option<String> {
        self.rec.again.refused.take()
    }
}

/// What uses of an interface read of one of its methods: name, parameters, result.
type Method = (String, Vec<(TyId, PassMode)>, TyId, bool);

fn methods_of(i: &IfaceInfo) -> Vec<Method> {
    let method = |m: &IfaceMethod| {
        let params = m.params.iter().map(|p| (p.ty, p.mode)).collect();
        (m.name.clone(), params, m.ret, m.rest)
    };
    i.methods.iter().map(method).collect()
}

/// Why an edit is refused that makes another body the first to need an adapter, whose functions
/// carry the place of that use.
const FIRST_USE: &str = "the edit changes where an interface is first used at other type arguments";

/// The same of a function that lists an object's keys, or of its place where it is written.
const FIRST_LIST: &str = "the edit changes where an object's keys are first listed";

/// The same of a conversion from `any` to a function type.
const FIRST_VIEW: &str = "the edit changes where a function type is first converted to from `any`";

/// What the literal or adapter being made takes of the one it was before.
#[derive(Clone, Default)]
pub(crate) struct Taken {
    /// The implementation it fills again.
    implementation: Option<u32>,
    /// The definitions it makes again: its class, then its methods.
    class: Option<DefId>,
    methods: Vec<DefId>,
}

/// What two literals must have in common for one to take the other's definitions: everything a
/// type's number stands for, as what was found out of the type is kept by its number.
pub(crate) struct Shape<'a> {
    pub name: &'a str,
    pub module: usize,
    pub generics: usize,
    pub fields: &'a [(String, TyId)],
    pub kind: AdtKind,
    pub iface: DefId,
    pub iface_args: &'a [TyId],
}

impl Ctx<'_> {
    /// The classes among `made`, definitions of bodies that are checked again, are there for
    /// their literals.
    pub(super) fn offer_again(&mut self, made: impl Iterator<Item = DefId>) {
        let adapters: Vec<Made> = (self.iface_adapters.values())
            .map(|a| Made {
                def: a.def,
                impl_index: a.impl_index,
            })
            .collect();
        let made: Vec<DefId> = made.collect();
        let (lists, written) = self.kept_lists.take_made(&made);
        self.object_impls.keep(written.clone(), vec![], vec![]);
        self.rec.again.lists.extend(lists);
        self.rec.again.written_lists.extend(written);
        let own = made.iter().filter(|d| self.literal_ifaces.contains(d));
        self.rec.again.ifaces.extend(own);
        for def in made {
            (self.rec.again.adapters).extend(adapters.iter().filter(|a| a.def == def));
            if !self.literal_structs.contains(&def) {
                continue;
            }
            let of = |i: &ImplDef| matches!(self.ty.kind(i.ty), TyKind::Adt(d, _) if *d == def);
            if let Some(i) = self.impls.iter().position(of) {
                let impl_index = i as u32;
                self.rec.again.left.push(Made { def, impl_index });
            }
        }
    }

    /// The literal of shape `s` is about to be made: with the definitions of one of the same
    /// shape, if there is one left. [`Self::made_again`] ends it.
    pub(crate) fn make_again(&mut self, s: &Shape) -> Taken {
        let same = |m: &Made| {
            let (Some(a), Some(i)) = (self.adt(m.def), self.impls.get(m.impl_index as usize))
            else {
                return false;
            };
            a.name == s.name
                && a.module == s.module
                && a.kind == s.kind
                && a.generics.len() == s.generics
                && i.iface == s.iface
                && i.iface_args == s.iface_args
                && a.fields.len() == s.fields.len()
                && (a.fields.iter().zip(s.fields)).all(|(f, (n, t))| f.name == *n && f.ty == *t)
        };
        let at = self.rec.again.left.iter().position(same);
        let m = at.map(|at| self.rec.again.left.remove(at));
        self.take_again(m)
    }

    /// Is the adapter with class `def`, which is needed now, used as it is? Not when a body being
    /// checked again made it: it is made again. One made after that body's first check is another
    /// one's, which now isn't the first to need it.
    pub(crate) fn adapter_stays(&mut self, def: DefId) -> bool {
        let again = &mut self.rec.again;
        let body = self.checking.iter().rev().find_map(|d| again.ends.get(d));
        if body.is_some_and(|&end| def.0 as usize >= end) {
            again.refused = Some(FIRST_USE.into());
        }
        !again.adapters.iter().any(|a| a.def == def)
    }

    /// The function `def`, which lists an object's keys, is needed at `at` and there: one a body
    /// being checked again made is written by now, and stands for a place in it.
    pub(crate) fn list_stays(&mut self, def: DefId, at: Span) {
        let same = self.fn_info(def).span == at;
        let again = &mut self.rec.again;
        let body = self.checking.iter().rev().find_map(|d| again.ends.get(d));
        let own = again.written_lists.iter().position(|d| *d == def);
        let moved = own.is_some_and(|i| {
            again.written_lists.remove(i);
            !same
        });
        if moved || body.is_some_and(|&end| def.0 as usize >= end) {
            again.refuse(FIRST_LIST.into());
        }
    }

    /// The adapter `key` is about to be made, as [`Self::make_again`] says of a literal.
    pub(crate) fn make_adapter_again(&mut self, key: &(DefId, Vec<TyId>, Vec<TyId>)) -> Taken {
        let def = self.iface_adapters.get(key).map(|a| a.def);
        let at = def.and_then(|def| self.rec.again.adapters.iter().position(|a| a.def == def));
        let m = at.map(|at| self.rec.again.adapters.remove(at));
        self.take_again(m)
    }

    /// What is made next is made in the definitions of `m`. Gives what was being made around it.
    fn take_again(&mut self, m: Option<Made>) -> Taken {
        let Some(m) = m else {
            return std::mem::take(&mut self.rec.again.taken);
        };
        let methods = self.impls[m.impl_index as usize].methods.clone();
        self.promise_forwarders
            .retain(|(d, _)| !methods.contains(d));
        self.forget_method_field_sites(m.def);
        let taken = Taken {
            class: Some(m.def),
            implementation: Some(m.impl_index),
            methods,
        };
        std::mem::replace(&mut self.rec.again.taken, taken)
    }

    /// The literal or adapter is made; `around`: what [`Self::make_again`] gave.
    pub(crate) fn made_again(&mut self, around: Taken) {
        self.rec.again.taken = around;
    }

    /// Why what the bodies checked again made isn't what it was, if it isn't.
    pub(super) fn made_otherwise(&mut self) -> Option<String> {
        let again = &mut self.rec.again;
        let unmade = !std::mem::take(&mut again.adapters).is_empty();
        let unseen = !std::mem::take(&mut again.views).is_empty();
        let unlisted = !std::mem::take(&mut again.written_lists).is_empty();
        (again.refused.take())
            .or(unmade.then(|| FIRST_USE.into()))
            .or(unseen.then(|| FIRST_VIEW.into()))
            .or(unlisted.then(|| FIRST_LIST.into()))
    }

    /// The definition that `info`, about to be made, is made in again, if the literal being made
    /// has one for it.
    pub(crate) fn taken_again(&mut self, info: &DefInfo) -> Option<DefId> {
        match info {
            DefInfo::Adt(_) => self.rec.again.taken.class.take(),
            DefInfo::Fn(f) if !self.rec.again.taken.methods.is_empty() => {
                let methods = &self.rec.again.taken.methods;
                let at = methods
                    .iter()
                    .position(|d| self.try_fn(*d).is_some_and(|m| m.name == f.name))?;
                Some(self.rec.again.taken.methods.remove(at))
            }
            // (Two that agree in these are one: of one type the values' list and the entries' differ,
            // a list of `V` and one of pairs with a `V` in them, and `<open>`'s other property
            // follows from the type of its values.)
            DefInfo::Fn(f) => {
                let same = |d: &DefId| {
                    self.try_fn(*d).is_some_and(|g| {
                        let types = |f: &FnInfo| f.params.iter().map(|p| p.ty).collect::<Vec<_>>();
                        g.name == f.name && g.ret == f.ret && types(g) == types(f)
                    })
                };
                let at = self.rec.again.lists.iter().position(same)?;
                Some(self.rec.again.lists.remove(at))
            }
            _ => None,
        }
    }

    /// The requirements of the conversions at the places `inside` are there for the bodies'.
    pub(super) fn offer_converts(&mut self, inside: impl Fn(&Span) -> bool) {
        let convert = |op: TyId| matches!(self.ty.kind(op), TyKind::Op(TyOp::Convert(_), _));
        let mut ops: Vec<TyId> = (self.type_level.op_sites.iter())
            .filter(|(op, at)| inside(at) && convert(**op))
            .map(|(op, _)| *op)
            .collect();
        ops.sort_unstable();
        self.rec.again.converts = ops;
    }

    /// The conversions at the places `inside` that were the first to a function type are to be
    /// found again.
    pub(super) fn offer_views(&mut self, inside: impl Fn(&Span) -> bool) {
        let pending = self.fn_views.pending.iter();
        self.rec.again.views = pending.filter(|p| inside(&p.2)).map(|p| p.0).collect();
        self.rec.again.views_found.clear();
    }

    /// Is a conversion to the function type `t`, which one was seen to before, the first one again,
    /// of a body checked again? Another body that was the first to convert to it after the check of
    /// this one began no longer is, or may not be.
    pub(crate) fn view_again(&mut self, t: TyId) -> bool {
        let again = &mut self.rec.again;
        if let Some(at) = again.views.iter().position(|v| *v == t) {
            again.views_found.push(again.views.remove(at));
            return true;
        }
        if again.views_found.contains(&t) {
            return false;
        }
        let before = &again.views_before;
        if let Some(&before) = self.checking.iter().rev().find_map(|d| before.get(d)) {
            if self.fn_views.pending.iter().skip(before).any(|p| p.0 == t) {
                again.refuse(FIRST_VIEW.into());
            }
        }
        false
    }

    /// The requirement `TyOp::Convert` over `args` of a conversion at `span` in `module`, and its
    /// number.
    pub(crate) fn convert_op(&mut self, args: Vec<TyId>, module: usize, span: Span) -> (u32, TyId) {
        let same = |op: &TyId| matches!(self.ty.kind(*op), TyKind::Op(_, a) if *a == args);
        if let Some(at) = self.rec.again.converts.iter().position(same) {
            let op = self.rec.again.converts.remove(at);
            if let TyKind::Op(TyOp::Convert(site), _) = *self.ty.kind(op) {
                self.type_level.op_sites.insert(op, span);
                return (site, op);
            }
        }
        let site = self.type_level.converts_made;
        self.type_level.converts_made += 1;
        let op = self.ty.intern(TyKind::Op(TyOp::Convert(site), args));
        self.type_level.op_sites.entry(op).or_insert(span);
        self.type_level.op_modules.entry(op).or_insert(module);
        (site, op)
    }

    /// The interface of a literal in `module` with `fields` and methods named `methods`, over
    /// `generics` type parameters, for the same literal checked again: without its methods, which
    /// [`Self::own_iface_made`] compares once they are known again.
    pub(crate) fn own_iface_again(
        &mut self,
        fields: &[FieldInfo],
        methods: &[String],
        (module, generics, span): (usize, usize, Span),
    ) -> Option<DefId> {
        let same = |d: &DefId| {
            self.iface(*d).is_some_and(|i| {
                i.module == module
                    && i.generics.len() == generics
                    && i.fields.len() == fields.len()
                    && (i.fields.iter().zip(fields)).all(|(a, b)| a.name == b.name && a.ty == b.ty)
                    && i.methods.iter().map(|m| &m.name).eq(methods)
            })
        };
        let at = self.rec.again.ifaces.iter().position(same)?;
        let d = self.rec.again.ifaces.remove(at);
        let DefInfo::Iface(i) = &mut self.info[d.0 as usize] else {
            return None;
        };
        let had = methods_of(i);
        i.methods.clear();
        i.fields = fields.to_vec();
        i.span = span;
        self.def_spans[d.0 as usize] = span;
        self.rec.again.due.push((d, had));
        Some(d)
    }

    /// The methods of a literal's interface `d` are known. The same ones as before, where it is
    /// one made again: what was found out of the type is kept by its number.
    pub(crate) fn own_iface_made(&mut self, d: DefId) {
        let Some(at) = self.rec.again.due.iter().position(|(i, _)| *i == d) else {
            return;
        };
        let (_, had) = self.rec.again.due.remove(at);
        if self.iface(d).is_some_and(|i| methods_of(i) != had) {
            let why = "the edit changes the type of an object literal with accessors or `this`";
            self.rec.again.refused = Some(why.into());
        }
    }

    /// The number the literal's implementation will have.
    pub(crate) fn literal_impl(&self) -> u32 {
        let new = self.impls.len() as u32;
        self.rec.again.taken.implementation.unwrap_or(new)
    }

    /// Adds the literal's implementation, as number [`Self::literal_impl`].
    pub(crate) fn push_literal_impl(&mut self, i: ImplDef) {
        match self.rec.again.taken.implementation.take() {
            Some(at) => self.impls[at as usize] = i,
            None => self.impls.push(i),
        }
    }
}
