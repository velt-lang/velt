//! Fields of a dynamic type (`any`, `unknown`) in the flow graph (#4688): what the program stores
//! in one, under the field's name, has a node ([`Node::DynField`]). An object of a class with such
//! a field that crosses takes it along (`types::crossing_fns`), and not everything
//! the program made dynamic.
//!
//! A store whose value the graph can't trace leaves a field open to everything made dynamic
//! ([`untraced_field`]). One that copies a field (`m.data = this.data`, `m.data ??= 1`, a spread)
//! is traced: the value comes from that field's node ([`Walk::trace`]).

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use velt_common::Span;

use crate::hir::{
    AdtKind, Callee, DefId, Expr, ExprKind as E, Intrinsic, Lit, LocalId, TyId, TyKind,
};

use super::super::module_installs::initializer;
use super::super::{containers, from_std, types, unknown_callees};
use super::{Graph, Node, To, UntypedCall, Walk, STORE, STORED};

/// A store in a member of an `any`, `x.key = v`.
#[derive(Clone, PartialEq)]
pub(in crate::ownership::local_async) struct AnyStore {
    /// The key, if it is known.
    pub key: Option<String>,
    /// The nodes of `v` and of `x`.
    pub value: usize,
    pub object: usize,
    /// The function the store is in.
    pub at: DefId,
}

/// An element of a container of dynamic values, read by the program (`xs[0]`, `m.get(k)`), which
/// `super::super::containers` may know.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::ownership::local_async) enum Read {
    /// By the expression there.
    At(DefId, Span),
    /// By a pattern, into the local.
    Local(DefId, LocalId),
}

/// Which [`Node::DynField`] holds what the program stores in a field of a dynamic type: a field of
/// one of the program's classes by the class declaring it, as another class's field of that name
/// holds other values (#4713); a field of an object type, an interface or a std type by its
/// name, as values of other types with a field of that name may be seen as one.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub(in crate::ownership::local_async) enum FieldKey {
    Class(DefId, String),
    Name(String),
}

impl FieldKey {
    pub(in crate::ownership::local_async) fn name(&self) -> &str {
        match self {
            FieldKey::Class(_, n) | FieldKey::Name(n) => n,
        }
    }
}

/// The [`FieldKey`] of field `index` of class or object type `def`.
pub(in crate::ownership::local_async) fn field_key(
    cx: &crate::ctx::Ctx,
    def: DefId,
    index: u32,
) -> Option<FieldKey> {
    let DefInfo::Adt(a) = &cx.info[def.0 as usize] else {
        return None;
    };
    let name = a.fields.get(index as usize)?.name.clone();
    if a.kind != AdtKind::Class || cx.scopes[a.module].is_std {
        return Some(FieldKey::Name(name));
    }
    // A base class's fields come first: the field is the topmost base's that has it.
    let mut decl = def;
    while let DefInfo::Adt(a) = &cx.info[decl.0 as usize] {
        let base = match a.base.map(|b| cx.ty.kind(b)) {
            Some(TyKind::Adt(b, _)) => *b,
            _ => break,
        };
        match &cx.info[base.0 as usize] {
            DefInfo::Adt(b) if b.fields.get(index as usize).is_some_and(|f| f.name == name) => {
                decl = base;
            }
            _ => break,
        }
    }
    Some(FieldKey::Class(decl, name))
}

impl Walk<'_, '_> {
    /// The node of field `index` of class or object type `def`, if its type is a dynamic one.
    pub(super) fn dyn_field(&mut self, def: DefId, index: u32) -> Option<usize> {
        let DefInfo::Adt(a) = &self.cx.info[def.0 as usize] else {
            return None;
        };
        let f = a.fields.get(index as usize)?;
        if !types::is_dynamic(self.cx, f.ty) {
            return None;
        }
        let ty = f.ty;
        let key = field_key(self.cx, def, index)?;
        if let Some(&n) = self.g.dyn_fields.get(&key) {
            return Some(n);
        }
        let k = self.g.dyn_fields.len() as u32;
        let n = self.g.node(Node::DynField(k), ty);
        self.g.seeds.push((n, STORED, None));
        self.g.dyn_fields.insert(key, n);
        Some(n)
    }

    /// In `Error`'s setter of `cause`: the value it is given is in the options the error keeps, as
    /// one written in a literal of them is. What std stores in its own classes isn't followed.
    pub(super) fn cause_set(&mut self) {
        let field = crate::names_cause::options_field(self.cx);
        let (Some(p), Some((d, i))) = (self.f.params.last(), field) else {
            return;
        };
        let value = self.local(p.local, p.ty);
        self.g.counted.insert(value);
        self.g.cause_param = Some(value);
        if let Some(n) = self.dyn_field(d, i) {
            self.g.srcs[n].push((value, None));
        }
    }

    /// In std's writes to the object that a record is a view of, which the compiler alone calls: the
    /// value is one written to the record (`Graph::view_stores`).
    pub(super) fn view_write(&mut self) {
        if let Some(p) = self.f.params.get(2) {
            let value = self.local(p.local, p.ty);
            self.g.counted.insert(value);
            self.g.writes_views = true;
        }
    }

    /// The node of `place`, if it is a field of a dynamic type.
    pub(super) fn dyn_place(&mut self, place: &Expr) -> Option<usize> {
        let E::Field { base, index, .. } = &place.kind else {
            return None;
        };
        let mut t = base.ty;
        loop {
            match self.cx.ty.kind(t) {
                TyKind::Option(x, _) | TyKind::Shared(x) => t = *x,
                TyKind::Adt(d, _) => return self.dyn_field(*d, *index),
                _ => return None,
            }
        }
    }

    /// `x.key = v` on an `any`: the object may be one with a field of a dynamic type under any name.
    pub(super) fn any_store(&mut self, e: &Expr, args: &[Expr], to: To) {
        let key = match args.get(1).map(|k| &k.kind) {
            Some(E::Lit(Lit::Str(s))) => Some(s.to_string()),
            _ => None,
        };
        if let [object, rest @ .., value] = args {
            let k = self.g.any_stores.len() as u32;
            let n = self.g.node(Node::AnyStore(k), value.ty);
            // Or a setter of that name is called.
            let call = self.g.untyped_calls.len() as u32;
            let callee = self.g.node(Node::UntypedCallee(call), object.ty);
            self.g.untyped_calls.push(UntypedCall {
                callee,
                name: key.as_ref().map(|k| format!("set {k}")),
                method: true,
                args: vec![n],
                spread: false,
                span: e.span,
                home: self.home,
            });
            self.g.any_stores.push(AnyStore {
                key,
                value: n,
                object: callee,
                at: self.d,
            });
            self.value(object, To::Node(callee, None));
            // A member of a member (`x.a.key = v`) is part of `x` too.
            let mut x = object;
            while let E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } = &x.kind
            {
                use Intrinsic as I;
                let (true, Some(of)) = (
                    matches!(i, I::AnyGet | I::AnyIndex | I::Share | I::AnyTo),
                    args.first(),
                ) else {
                    break;
                };
                x = of;
            }
            let part = !std::ptr::eq(x, object);
            if part && matches!(x.kind, E::Local(..) | E::Field { .. } | E::Global(_)) {
                self.value(x, To::Node(callee, None));
            }
            self.g.seeds.push((callee, STORED, None));
            rest.iter().for_each(|a| self.value(a, STORE));
            self.value(value, To::Node(n, None));
            self.g.seeds.push((n, STORED, None));
        }
        self.unknown(e, to);
    }

    /// The value of `e`, of unknown origin, flows into node `m`: where from, as far as a field of a
    /// dynamic type that gets it is concerned. Is it an element of a container ([`Read`])?
    pub(super) fn trace(&mut self, e: &Expr, m: usize) -> bool {
        // A field of one of std's classes holds what std stored there, which isn't followed.
        let field = self
            .dyn_place(e)
            .filter(|_| !self.std && !self.std_field(e));
        if let Some(n) = field {
            self.g.srcs[m].push((n, None));
        } else if types::carries_fn(self.cx, e.ty) && !self.plain(e) {
            return self.origin(e, m);
        }
        false
    }

    /// The value of `e`, which may hold a function, flows into node `m`: an element of a container
    /// (is it?), or a value the graph can't trace.
    fn origin(&mut self, e: &Expr, m: usize) -> bool {
        let read = !self.std && containers::reads_element(self.cx, e);
        match read {
            true => self.read(m, Read::At(self.d, e.span)),
            false => {
                if !self.std {
                    self.g.origins.entry(m).or_default().insert((self.d, e.ty));
                }
                self.mark_opaque(m)
            }
        }
        read
    }

    /// The call of `f` gives the elements of a container to a closure among its arguments.
    pub(super) fn callbacks(&mut self, f: DefId, args: &[Expr]) {
        if self.std {
            return;
        }
        for (c, l, ty) in containers::given_elements(self.cx, f, args) {
            let n = self.g.node(Node::Local(c, l), ty);
            self.g.given.insert(n);
            self.read(n, Read::Local(c, l));
        }
        // An element that holds dynamic values (`[k, x]` of an `Object.entries(o)`) is part of the
        // container, which says what is in it.
        for (c, l, ty) in containers::given_parts(self.cx, f, args) {
            let Some(from) = variable(self.cx, &args[0]) else {
                return;
            };
            let from = self.local(from, args[0].ty);
            let n = self.g.node(Node::Local(c, l), ty);
            self.g.srcs[n].push((from, None));
            self.g.parts.insert(n);
        }
    }

    pub(super) fn read(&mut self, m: usize, r: Read) {
        let reads = self.g.reads.entry(m).or_default();
        if !reads.contains(&r) {
            reads.push(r);
        }
    }

    /// A value the graph can't trace flows into node `m` here.
    fn mark_opaque(&mut self, m: usize) {
        match self.std {
            true => self.g.std_opaque[m] = true,
            false => self.g.opaque[m] = true,
        }
    }

    /// Is `e` a field of one of std's classes?
    fn std_field(&self, e: &Expr) -> bool {
        let E::Field { base, .. } = &e.kind else {
            return false;
        };
        let mut t = base.ty;
        while let TyKind::Option(x, _) | TyKind::Shared(x) = self.cx.ty.kind(t) {
            t = *x;
        }
        matches!(self.cx.ty.kind(t), TyKind::Adt(d, _) if super::super::containers::std_type(self.cx, *d))
    }

    /// Does `e` give no function, whatever its type: a literal, or a sum of `any`s?
    fn plain(&self, e: &Expr) -> bool {
        match &e.kind {
            E::Lit(_) | E::ConstArray(_) => true,
            E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } => match (i, args.as_slice()) {
                (Intrinsic::FieldAbsent, _) => true,
                // The value converted has its own origin ([`Self::converted`]).
                (Intrinsic::AnyTo | Intrinsic::AnyToExact, [x, ..]) => {
                    types::is_dynamic(self.cx, x.ty) && types::is_dynamic(self.cx, e.ty)
                }
                _ => false,
            },
            E::Call {
                callee: Callee::Def(f, _),
                args,
            } => self.plain_call(*f, args),
            _ => false,
        }
    }

    /// Does the call of `f` give nothing of the program's that carries a function: one of std's
    /// that gets none?
    fn plain_call(&self, f: DefId, args: &[Expr]) -> bool {
        let Some(info) = self.cx.try_fn(f) else {
            return false;
        };
        let carries = |a: &Expr| types::carries_fn(self.cx, a.ty);
        self.cx.scopes[info.module].is_std
            && (info.name.ends_with("::anyAdd") || !args.iter().any(carries))
    }

    /// Where the values of a dynamic type come from that the call `e` of std's `f` gives to `to`.
    fn std_gives(&mut self, e: &Expr, f: DefId, targs: &[TyId], args: &[Expr], to: To) {
        let To::Node(m, _) = to else {
            return;
        };
        let gives = from_std::gives(self.cx, f, targs, args);
        for c in gives.returned {
            let r = self.ret_node(c);
            self.g.srcs[m].push((r, None));
            self.g.returned_to.entry(r).or_insert(m);
        }
        // An element of a container is what was put in it.
        if gives.other && !containers::reads_element(self.cx, e) {
            self.g.std_given.insert(m);
        }
    }

    /// The result of the call `e` of `f`, a function of std the graph follows into, with the type
    /// arguments `targs`, goes to `to`.
    pub(super) fn std_result(
        &mut self,
        e: &Expr,
        (f, targs): (DefId, &[TyId]),
        args: &[Expr],
        to: To,
    ) {
        let Some(info) = self.cx.try_fn(f) else {
            return;
        };
        let (ret, std) = (info.ret, self.cx.scopes[info.module].is_std);
        if !std {
            return;
        }
        if !self.std {
            from_std::filled_fields(self.cx, f, e.ty, &mut self.g.std_fields);
            self.std_gives(e, f, targs, args, to);
        }
        if let To::Node(m, _) = to {
            if !self.plain_call(f, args) && types::carries_fn(self.cx, e.ty) {
                self.origin(e, m);
            }
        }
        if self.std {
            return;
        }
        // A function that std's generic code gives (`reduce`) is one it got or was given by a
        // callback, which the graph doesn't follow out of std.
        if !types::mentions_param(self.cx, ret) {
            return;
        }
        // An array, object or promise of functions (`fns.slice()`, a record literal) has its
        // functions only in the call's own type: std's result is of its type parameter. A local
        // or a parameter of the program's takes that type; where the value crosses at once
        // (`c.send({ f })`) or goes on into std's generic code (`new Mutex({ f })`), none does.
        let untyped = match to {
            To::Flag(..) => true,
            To::Node(m, _) => super::super::unknown_callees::std_node(self.cx, self.g, m),
            To::Drop => false,
        };
        if types::fn_like(self.cx, e.ty)
            || untyped && !self.plain_call(f, args) && types::carries_fn(self.cx, e.ty)
        {
            self.unknown(e, to);
        }
    }

    /// Is `e` an object literal without a spread, or a constant made of one that [`Self::global`]
    /// follows?
    pub(super) fn literal(&self, e: &Expr) -> bool {
        match &e.kind {
            E::AdtLit { spread, .. } => spread.is_none(),
            &E::Global(d) => {
                let cx = self.cx;
                (cx.global(d)).is_some_and(|g| !g.mutable && !cx.scopes[g.module].is_std)
                    && initializer(cx, d).is_some_and(|i| match &i.kind {
                        E::AdtLit { spread, .. } => spread.is_none(),
                        _ => false,
                    })
            }
            _ => false,
        }
    }

    /// The module constant or variable `d`, read by `e`.
    pub(super) fn global(&mut self, e: &Expr, d: DefId, to: To) {
        if types::is_dynamic(self.cx, e.ty) {
            let n = self.g.node(Node::Global(d), e.ty);
            self.connect(n, to);
        }
        self.unknown(e, to);
        // A constant of the program that is given a function, or an object of functions, is that
        // one (`const handler = (k) => …; installOnWorkers(handler)`).
        let cx = self.cx;
        let program = (cx.global(d)).is_some_and(|g| !g.mutable && !cx.scopes[g.module].is_std);
        if let (true, Some(init)) = (program, initializer(cx, d)) {
            if let E::Closure(_) | E::FnRef(..) | E::AdtLit { .. } = init.kind {
                // One that names itself through another is followed once.
                if !self.g.consts.contains(&d) {
                    self.g.consts.push(d);
                    self.value(init, to);
                    self.g.consts.pop();
                }
            }
        }
    }

    /// The call `e` of std's `thrownInside(x)` gives `to` what was thrown: the error `x`, or the value
    /// it carries.
    pub(super) fn thrown_inside(&mut self, e: &Expr, x: &Expr, to: To) {
        let n = self.g.node(Node::Conv(self.g.nodes.len() as u32), e.ty);
        self.value(x, To::Node(n, None));
        self.g.unknown[n] = true;
        self.g.opaque[n] = true;
        self.g.caught.insert(n);
        self.connect(n, to);
    }

    /// `value` is stored in `place`, no local.
    pub(super) fn store(&mut self, place: &Expr, value: &Expr) {
        let field = self
            .dyn_place(place)
            .or_else(|| self.fn_store(place, value));
        let node = match (&place.kind, field) {
            (_, Some(n)) => Some(n),
            (E::Global(d), _) if types::is_dynamic(self.cx, place.ty) => {
                let n = self.g.node(Node::Global(*d), place.ty);
                self.g.seeds.push((n, STORED, None));
                Some(n)
            }
            _ => None,
        };
        self.store_in(node, value);
    }

    /// `value` is stored in node `n`, a field's or a variable's of a dynamic type; with none, in
    /// the heap. What std stores in its own fields is left to std, but for a value it makes dynamic
    /// there.
    pub(super) fn store_in(&mut self, n: Option<usize>, value: &Expr) {
        match n {
            Some(n)
                if !self.std
                    || matches!(value.kind, E::ToDyn { .. })
                    || super::call::takes_out(self.cx, value) =>
            {
                self.value(value, To::Node(n, None))
            }
            _ => self.value(value, STORE),
        }
    }

    /// `e` takes `x`, a value of a dynamic type, as another type: the same value, if that is a
    /// dynamic one, or an object it holds.
    pub(super) fn converted(&mut self, e: &Expr, x: &Expr, to: To) {
        let dynamic = |t| types::is_dynamic(self.cx, t);
        // Not the object lowering makes of a list of the fields of one of the same type, for a spread of
        // it (`crate::spread_sources`): it holds what is stored in those.
        let copied = lists_fields(self.cx, x);
        let holds_fn = !copied && types::carries_fn(self.cx, e.ty) && may_hold_fn(self.cx, x);
        if !dynamic(e.ty) && holds_fn {
            self.g.fn_fields.converted.push((self.d, e.ty));
        }
        let mut fields = vec![];
        if !self.std {
            // The object may be one of a union, or absent (`new Error(m, o)`, whose options are
            // optional).
            let t = self.cx.ty.opt_payload(e.ty).unwrap_or(e.ty);
            let members = types::union_members(self.cx, t).unwrap_or_else(|| vec![t]);
            for t in members {
                let TyKind::Adt(d, _) = *self.cx.ty.kind(t) else {
                    continue;
                };
                let n = match &self.cx.info[d.0 as usize] {
                    DefInfo::Adt(a) => a.fields.len() as u32,
                    _ => 0,
                };
                fields.extend((0..n).filter_map(|i| self.dyn_field(d, i)));
            }
        }
        if !dynamic(x.ty) || (!dynamic(e.ty) && fields.is_empty()) {
            self.value(x, STORE);
            return self.unknown(e, to);
        }
        let n = self.g.node(Node::Conv(self.g.nodes.len() as u32), x.ty);
        self.value(x, To::Node(n, None));
        self.g.seeds.push((n, STORED, None));
        if dynamic(e.ty) {
            self.connect(n, to);
        }
        // The object read from the dynamic value holds in its fields what that value does.
        for f in fields {
            self.g.srcs[f].push((n, None));
        }
        self.unknown(e, to);
    }
}

/// May `x`, a value of a dynamic type, hold a function, itself or in what it holds? Not a text or a
/// number made dynamic to be taken as a type parameter (`"" as K`).
fn may_hold_fn(cx: &crate::ctx::Ctx, x: &Expr) -> bool {
    match &x.kind {
        E::ToDyn { expr, .. } => may_hold_fn(cx, expr),
        _ => types::carries_fn(cx, x.ty),
    }
}

/// The variable whose value `e` is, or a share of it, or has the same elements
/// (`Object.entries(o)`).
fn variable(cx: &crate::ctx::Ctx, e: &Expr) -> Option<LocalId> {
    match &e.kind {
        E::Local(l, _) => Some(*l),
        E::Cast(x) | E::Upcast(x) => variable(cx, x),
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } => variable(cx, args.first()?),
        E::Call {
            callee: Callee::Def(f, _),
            args,
        } if containers::keeps_elements(cx, *f, args) => variable(cx, args.first()?),
        _ => None,
    }
}

impl Graph {
    /// The values stored in a member of an `any`, or of a view of an object, that may be the field
    /// `name`.
    pub(in crate::ownership::local_async) fn any_stores_in(&self, name: &str) -> Vec<usize> {
        let named = |s: &&AnyStore| s.key.as_ref().is_none_or(|k| k == name);
        (self.any_stores.iter().filter(named))
            .map(|s| s.value)
            .chain(self.view_values.iter().copied())
            .collect()
    }

    /// The nodes of what a value whose field has key `key` holds there (none stored through a
    /// type: what an `any`'s member took). A class's field holds what is stored through the
    /// class (and through an object type of that name: [`finish`]); an object type's, what is
    /// stored under that name through any type.
    pub(in crate::ownership::local_async) fn field_nodes(&self, key: &FieldKey) -> Vec<usize> {
        let name = FieldKey::Name(key.name().to_string());
        let mut out: Vec<usize> = match (key, self.dyn_fields.get(key)) {
            (FieldKey::Class(..), Some(&n)) => return vec![n],
            _ => self.dyn_fields.get(&name).copied().into_iter().collect(),
        };
        if let FieldKey::Name(_) = key {
            out.extend(self.class_fields_named(key.name()));
        }
        if out.is_empty() {
            out = self.any_stores_in(key.name());
        }
        out
    }

    /// The node of what is stored in a field with key `key`, as one node: none where it is
    /// spread over several (an object type's field of a name classes have too).
    pub(in crate::ownership::local_async) fn field_node(&self, key: &FieldKey) -> Option<usize> {
        let name = FieldKey::Name(key.name().to_string());
        match key {
            FieldKey::Class(..) => self
                .dyn_fields
                .get(key)
                .or(self.dyn_fields.get(&name))
                .copied(),
            FieldKey::Name(n) if self.class_fields_named(n).next().is_some() => None,
            FieldKey::Name(_) => self.dyn_fields.get(key).copied(),
        }
    }

    fn class_fields_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = usize> + 'a {
        (self.dyn_fields.iter())
            .filter(move |(k, _)| matches!(k, FieldKey::Class(_, n) if n == name))
            .map(|(_, &n)| n)
    }
}

/// Is `x` the list of an object's fields a spread of a typed proxy reads: a call of std's
/// `proxySpreadFields` or `proxySpreadFieldsUncaught` (`body/expr/spread_proxy.rs`)?
fn lists_fields(cx: &Ctx, x: &Expr) -> bool {
    let E::Call {
        callee: Callee::Def(d, _),
        ..
    } = &x.kind
    else {
        return false;
    };
    (cx.try_fn(*d)).is_some_and(|f| {
        let name = f.name.rsplit("::").next().unwrap_or_default();
        matches!(name, "proxySpreadFields" | "proxySpreadFieldsUncaught")
            && cx.scopes[f.module].is_std
    })
}

/// What is stored in a member of an `any` may be stored in each field of that name, and what is
/// stored through an object type in each class's field of that name (an object may be seen as
/// one).
pub(super) fn finish(g: &mut Graph) {
    let fields: Vec<(FieldKey, usize)> =
        g.dyn_fields.iter().map(|(k, &n)| (k.clone(), n)).collect();
    for (key, n) in fields {
        let stores = g.any_stores_in(key.name());
        g.srcs[n].extend(stores.into_iter().map(|s| (s, None)));
        if let FieldKey::Class(_, name) = &key {
            if let Some(&by_name) = g.dyn_fields.get(&FieldKey::Name(name.clone())) {
                g.srcs[n].push((by_name, None));
            }
        }
    }
}

/// May node `n` have a value the graph can't trace: one of unknown origin that isn't read from a
/// field of a dynamic type (its node's values are)?
pub(in crate::ownership::local_async) fn untraced_value(
    cx: &crate::ctx::Ctx,
    g: &Graph,
    n: usize,
) -> bool {
    g.unknown[n] && (g.opaque[n] || unknown_callees::std_node(cx, g, n))
}

/// May something the graph can't trace be stored in node `n`, a field of a dynamic type? Not what a
/// conversion into the dynamic type makes (`Node::Dyn`), which says itself what it holds, nor an
/// element of a container ([`Read`]): the nodes that get one go to `reads`.
pub(in crate::ownership::local_async) fn untraced_field(
    cx: &crate::ctx::Ctx,
    g: &Graph,
    n: usize,
    reads: &mut Vec<usize>,
) -> bool {
    let mut seen = rustc_hash::FxHashSet::default();
    let mut work = vec![n];
    while let Some(m) = work.pop() {
        if !seen.insert(m) || matches!(g.nodes[m], Node::Dyn(_) | Node::Lit(_)) {
            continue;
        }
        // A thrown value crosses as one ([`Walk::thrown_inside`]).
        if matches!(g.nodes[m], Node::Conv(_)) && g.caught.contains(&m) {
            continue;
        }
        // What a function of std gives is judged where it is called ([`Walk::std_result`]).
        if matches!(g.nodes[m], Node::Ret(_)) && unknown_callees::std_node(cx, g, m) {
            continue;
        }
        let given = g.given.contains(&m);
        let seed = match g.nodes[m] {
            _ if given => false,
            // A field nothing is stored in.
            Node::DynField(_) => false,
            _ if g.counted.contains(&m) => super::dynamic::called_unseen(cx, g, m),
            // With no source it may have a value the graph has no node for (a literal).
            _ if g.unknown[m] => super::dynamic::called_unseen(cx, g, m),
            _ => super::dynamic::untraced_seed(cx, g, m),
        };
        if g.opaque[m] || g.std_opaque[m] || seed {
            return true;
        }
        if g.reads.contains_key(&m) {
            reads.push(m);
        }
        let from = |s: &usize| !given || !matches!(g.nodes[*s], Node::Arg(..));
        work.extend(g.srcs[m].iter().map(|&(s, _)| s).filter(from));
    }
    false
}
