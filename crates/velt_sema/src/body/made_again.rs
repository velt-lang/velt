//! What the check of a body makes that no other body has, for a kept check that checks the body
//! again (`recheck::forget_all`): the same code gets the same, by number. That is the class, methods
//! and implementation of an object literal that implements an interface (`expr/iface_object.rs`),
//! the interface of its own a literal with accessors has (`expr/literal_iface.rs`), and the
//! requirement of a conversion that each instantiation decides (`TyOp::Convert`). New ones would come between the definitions and
//! types the bodies' check made and those the passes after it make, which would all get other
//! numbers than in the running version: nothing it was lowered to could be used again
//! (dev-warm-front-end.md step 3).

use crate::ctx::Ctx;
use velt_common::Span;

use crate::defs::{DefInfo, FieldInfo, IfaceInfo, IfaceMethod};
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
    /// The implementation the literal being made fills again.
    implementation: Option<u32>,
    /// The definitions it makes again: its class, then its methods.
    class: Option<DefId>,
    methods: Vec<DefId>,
    /// The interfaces of literals' own, and those given out with the methods they had, until the
    /// literal's are known ([`Ctx::own_iface_made`]).
    ifaces: Vec<DefId>,
    due: Vec<(DefId, Vec<Method>)>,
    /// The requirements of conversions (`TyOp::Convert`).
    converts: Vec<TyId>,
    /// Why the bodies can't be checked again here: an interface came out other than it was.
    pub(super) refused: Option<String>,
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
        let made: Vec<DefId> = made.collect();
        let own = made.iter().filter(|d| self.literal_ifaces.contains(d));
        self.rec.again.ifaces.extend(own);
        for def in made {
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
    pub(crate) fn make_again(&mut self, s: &Shape) {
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
        let Some(at) = self.rec.again.left.iter().position(same) else {
            return;
        };
        let m = self.rec.again.left.remove(at);
        let methods = self.impls[m.impl_index as usize].methods.clone();
        self.promise_forwarders
            .retain(|(d, _)| !methods.contains(d));
        self.forget_method_field_sites(m.def);
        let again = &mut self.rec.again;
        again.class = Some(m.def);
        again.implementation = Some(m.impl_index);
        again.methods = methods;
    }

    /// The literal is made.
    pub(crate) fn made_again(&mut self) {
        let again = &mut self.rec.again;
        (again.class, again.implementation) = (None, None);
        again.methods.clear();
    }

    /// The definition that `info`, about to be made, is made in again, if the literal being made
    /// has one for it.
    pub(crate) fn taken_again(&mut self, info: &DefInfo) -> Option<DefId> {
        match info {
            DefInfo::Adt(_) => self.rec.again.class.take(),
            DefInfo::Fn(f) if !self.rec.again.methods.is_empty() => {
                let methods = &self.rec.again.methods;
                let at = methods
                    .iter()
                    .position(|d| self.try_fn(*d).is_some_and(|m| m.name == f.name))?;
                Some(self.rec.again.methods.remove(at))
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
        let site = self.type_level.converts.len() as u32;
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
        self.rec.again.implementation.unwrap_or(new)
    }

    /// Adds the literal's implementation, as number [`Self::literal_impl`].
    pub(crate) fn push_literal_impl(&mut self, i: ImplDef) {
        match self.rec.again.implementation.take() {
            Some(at) => self.impls[at as usize] = i,
            None => self.impls.push(i),
        }
    }
}
