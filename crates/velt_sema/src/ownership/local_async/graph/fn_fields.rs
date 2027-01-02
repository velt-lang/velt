//! Fields of a function type in the flow graph (#6013): what the program stores in one has a node
//! ([`Node::FnField`]), so that an object that crosses takes the closures stored in its own
//! fields, and not every closure of that type the program keeps somewhere.
//!
//! A field is *open* when a value the graph can't trace may be in it (one read from an array, one
//! an unknown caller passes): what crosses with it is then told by its type, as for an array of
//! functions. A field read from another such field is traced: it holds what that one does.
//! Fields whose type mentions a type parameter, and std's own, are always told by type.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnKind};
use crate::hir::{
    AdtKind, Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, Pat, PatKind, TyId, TyKind,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::super::{call_sites, types};
use super::any_stores::{self, Stored};
use super::records::{self, Put};
use super::{field_key, FieldKey, Graph, Node, Walk, Why, STORED};

/// What the graph knows of the fields of a function type.
#[derive(Clone, Default, PartialEq)]
pub(in crate::ownership::local_async) struct FnFields {
    /// The [`Node::FnField`] of each field the program stores in or reads.
    nodes: FxHashMap<FieldKey, usize>,
    /// User classes' initialized callback containers, except on objects taken from an any.
    pub(in crate::ownership::local_async) containers: FxHashSet<String>,
    /// Per node: the fields whose values are read into it.
    reads: FxHashMap<usize, Vec<FieldKey>>,
    /// The nodes that get a value the graph can't trace, and those that get one that holds no
    /// closure (`null`, a named function) or that a call through a function value returns, whose
    /// closures are found where the node crosses (`call_sites::crossing_results`).
    loose: FxHashSet<usize>,
    plain: FxHashSet<usize>,
    /// Per node: may it hold a function the graph can't trace? Once the graph is built.
    open: Vec<bool>,
    /// The fields that may hold one, whatever the nodes say: those of an object made from a
    /// dynamic value, and those an initializer outside every function body stores in.
    open_keys: FxHashSet<FieldKey>,
    /// Literal stores with a generic field type. These have no function node
    /// in the body that makes the object, even for a function at the call.
    generic_literals: FxHashSet<FieldKey>,
    /// The caller-side nodes made by `field_argument`. A generic literal
    /// that supplies one of these fields may be visited after its caller.
    arguments: Vec<usize>,
    /// The program stores functions where the graph can't tell the field (`o[k] = f` in a generic
    /// function): every field is open.
    all_open: bool,
    /// An object of a class is seen as one of an object type, or the other way round, without
    /// being made anew: their fields of a name are taken as one.
    classes_seen: bool,
    /// What is stored in a member of an `any`, which may be a field.
    by_any: Vec<Stored>,
    /// The names of the fields of a function type, or of a dynamic one, of the object types dynamic
    /// values are taken as: such a value is the object itself, of a class or not, so what is stored in
    /// the field of that name is in the object's own. With the node of a dynamic one.
    viewed: FxHashMap<String, Option<usize>>,
    /// What the program puts in records, which may be views of objects ([`records`]), and the types of the
    /// values of the records dynamic values are taken as.
    pub(super) in_records: Vec<Put>,
    pub(super) viewed_records: FxHashSet<TyId>,
    /// The variables that get a record made there, and those that get a value the graph doesn't follow.
    pub(super) made_records: FxHashSet<usize>,
    pub(super) other_values: FxHashSet<usize>,
    /// The functions called or named in initializers, outside every body: with arguments the graph doesn't
    /// have.
    outside: FxHashSet<DefId>,
    /// The types dynamic values are taken as, with the function doing so.
    pub(super) converted: Vec<(DefId, TyId)>,
}

/// The [`FieldKey`] of field `index` of class or object type `def`, if what is stored in it has a
/// node: one of the program's (or a package's) of a function type (or one that may be null).
pub(in crate::ownership::local_async) fn fn_field_key(
    cx: &Ctx,
    def: DefId,
    index: u32,
) -> Option<FieldKey> {
    let DefInfo::Adt(a) = &cx.info[def.0 as usize] else {
        return None;
    };
    let f = a.fields.get(index as usize)?;
    // A number names an element, which `o[0] = f` or `o[-1] = f` on an `any` stores without a name.
    let number = f.name.strip_prefix('-').unwrap_or(&f.name);
    let named = !number.starts_with(|c: char| c.is_ascii_digit());
    if !named || !types::fn_like(cx, f.ty) || types::mentions_param(cx, f.ty) {
        return None;
    }
    if cx.scopes[a.module].is_std {
        return None;
    }
    field_key(cx, def, index)
}

/// Does `e` hold no closure of the program's, whatever its type: `null`, or a named function?
fn plain(e: &Expr) -> bool {
    match &e.kind {
        E::Lit(_) | E::ConstArray(_) | E::FnRef(..) => true,
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::FieldAbsent),
            ..
        } => true,
        E::WrapSome(x) | E::Cast(x) => plain(x),
        _ => false,
    }
}

impl FnFields {
    /// A named object field with several inputs, all visible in the graph.
    pub(in crate::ownership::local_async) fn direct_fields<'a>(
        &'a self,
        g: &'a Graph,
    ) -> impl Iterator<Item = (&'a str, usize)> {
        self.nodes.iter().filter_map(move |(key, &n)| {
            let FieldKey::Name(name) = key else {
                return None;
            };
            if g.srcs[n].len() < 2
                || self.all_open
                || self.classes_seen
                || self.open_node(n)
                || self.viewed.contains_key(name)
                || !self.read_into(n).is_empty()
                || self.is_open_key(key)
                || self.any_stores_in(key).next().is_some()
            {
                return None;
            }
            Some((name.as_str(), n))
        })
    }

    /// The nodes of what a value whose field has key `key` holds there: a class's field holds what
    /// is stored through the class or an object type; an object type's, what is stored under that
    /// name through any type. A field with no node of its own holds what is stored in it through an
    /// `any` (one that has a node gets that too: [`finish`]).
    pub(in crate::ownership::local_async) fn nodes_of(&self, key: &FieldKey) -> Vec<usize> {
        let by_class_and_name = |name: &String| -> Vec<usize> {
            [key, &FieldKey::Name(name.clone())]
                .into_iter()
                .filter_map(|k| self.nodes.get(k).copied())
                .chain(self.viewed.get(name).copied().flatten())
                .collect()
        };
        let mut out: Vec<usize> = match key {
            FieldKey::Class(_, name) if self.viewed.contains_key(name) => by_class_and_name(name),
            _ if !self.classes_seen => self.nodes.get(key).copied().into_iter().collect(),
            FieldKey::Class(_, name) => by_class_and_name(name),
            FieldKey::Name(name) => (self.nodes.iter())
                .filter(|(k, _)| k.name() == name)
                .map(|(_, &n)| n)
                .collect(),
        };
        if !self.nodes.contains_key(key) {
            out.extend(self.any_stores_in(key));
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The nodes of what a store in a member of an `any` may put in the field `key`.
    fn any_stores_in<'a>(&'a self, key: &'a FieldKey) -> impl Iterator<Item = usize> + 'a {
        let stores = self.by_any.iter().filter(|s| s.may_be(key));
        stores.map(|s| s.value)
    }

    /// May entry `k` of `Graph::any_stores` be a store in any object with a field of that name?
    pub(in crate::ownership::local_async) fn in_any_object(&self, k: usize) -> bool {
        self.by_any.get(k).is_none_or(Stored::in_any_object)
    }

    /// May the field hold a function the graph can't trace?
    pub(in crate::ownership::local_async) fn is_open(&self, key: &FieldKey) -> bool {
        self.all_open
            // With no field graph, keep the type rule for fields a generic
            // literal can fill. An unrelated empty field still holds nothing.
            || (self.nodes.is_empty() && self.generic_literals.contains(key))
            || self.is_open_key(key)
            || self.nodes_of(key).iter().any(|&n| self.open_node(n))
    }

    /// Is the field open whatever its nodes say ([`Self::open_keys`])?
    fn is_open_key(&self, key: &FieldKey) -> bool {
        (self.open_keys.iter()).any(|k| match (k, key) {
            (FieldKey::Class(..), FieldKey::Class(..)) => k == key,
            _ if self.classes_seen => k.name() == key.name(),
            _ => k == key,
        })
    }

    /// May node `n` hold a function the graph can't trace?
    pub(in crate::ownership::local_async) fn open_node(&self, n: usize) -> bool {
        self.all_open || self.open.get(n).copied().unwrap_or(true)
    }

    /// The fields whose values are read into node `n`.
    pub(in crate::ownership::local_async) fn read_into(&self, n: usize) -> &[FieldKey] {
        self.reads.get(&n).map(Vec::as_slice).unwrap_or_default()
    }

    /// Variable `n` is bound to a part of a value.
    pub(super) fn binds_part(&mut self, n: usize) {
        self.other_values.insert(n);
        self.loosen(n);
    }

    /// Is `d` called or named where the graph doesn't walk ([`Self::outside`])?
    pub(super) fn is_named_outside(&self, d: DefId) -> bool {
        self.outside.contains(&d)
    }

    /// The nodes of what the program stores in the field `name` of an object other than by the object's own
    /// type or a member of an `any`: through a view, whose field is one of a function type, or in a record
    /// that may be a view.
    pub(super) fn stored_through_views<'a>(
        &'a self,
        cx: &'a Ctx,
        g: &'a Graph,
        name: &'a str,
    ) -> impl Iterator<Item = usize> + 'a {
        let by_view = (self.nodes.get(&FieldKey::Name(name.to_string())))
            .filter(|_| self.viewed.contains_key(name));
        let in_records = records::into_objects(cx, g, &self.viewed_records).into_iter();
        let in_records = in_records.filter(|s| s.is_named(name)).map(|s| s.value);
        by_view.copied().into_iter().chain(in_records)
    }

    /// Node `n` gets a value the graph can't trace.
    pub(super) fn loosen(&mut self, n: usize) {
        self.loose.insert(n);
    }
}

impl Walk<'_, '_> {
    /// The node of field `index` of class or object type `def`, if it has one ([`fn_field_key`]).
    pub(super) fn fn_field(&mut self, def: DefId, index: u32) -> Option<usize> {
        let key = fn_field_key(self.cx, def, index)?;
        let DefInfo::Adt(a) = &self.cx.info[def.0 as usize] else {
            return None;
        };
        Some(self.g.function_field(key, a.fields[index as usize].ty))
    }

    /// A caller may see a function field for `{ v: x }` with `x: T` or
    /// `x: (s: T) => void`, where the literal has no node for `v`.
    pub(super) fn untraced_literal_field(&mut self, def: DefId, index: u32) {
        let Some(a) = self.cx.adt(def) else { return };
        let Some(f) = a.fields.get(index as usize) else {
            return;
        };
        let t = self.cx.ty.opt_payload(f.ty).unwrap_or(f.ty);
        if matches!(self.cx.ty.kind(t), TyKind::Param(_))
            || (types::fn_like(self.cx, t) && types::mentions_param(self.cx, t))
        {
            if let Some(key) = field_key(self.cx, def, index) {
                self.g.fn_fields.generic_literals.insert(key);
            }
        }
    }

    /// The class or object type, and the index, of the field `place` is.
    fn field_of(&self, place: &Expr) -> Option<(DefId, u32)> {
        let E::Field { base, index, .. } = &place.kind else {
            return None;
        };
        let mut t = base.ty;
        loop {
            match self.cx.ty.kind(t) {
                TyKind::Option(x, _) | TyKind::Shared(x) => t = *x,
                TyKind::Adt(d, _) => return Some((*d, *index)),
                _ => return None,
            }
        }
    }

    /// The node `value` stored in `place`, no local, goes to, if the place is a field of a
    /// function type.
    pub(super) fn fn_store(&mut self, place: &Expr, value: &Expr) -> Option<usize> {
        match self.field_of(place) {
            Some((d, i)) => self.fn_field(d, i).or_else(|| {
                // In `put<T>(o: { v: T }, x: T)`, a concrete object with a
                // function field may be passed as o. Its name is the same
                // one the caller reads, even though T isn't a function yet.
                let a = self.cx.adt(d)?;
                if self.std || a.kind == AdtKind::Class || self.cx.scopes[a.module].is_std {
                    return None;
                }
                let t = self.cx.ty.opt_payload(place.ty).unwrap_or(place.ty);
                if !matches!(self.cx.ty.kind(t), TyKind::Param(_)) {
                    return None;
                }
                let key = field_key(self.cx, d, i)?;
                Some(self.g.function_field(key, place.ty))
            }),
            None => {
                let element = |t| matches!(self.cx.ty.kind(t), TyKind::Tuple(_));
                if let E::Field { base, .. } = &place.kind {
                    if !element(base.ty) && !plain(value) && types::carries_fn(self.cx, value.ty) {
                        self.g.fn_fields.all_open = true;
                    }
                }
                None
            }
        }
    }

    /// Read a function field in the caller, even in `send(o.f)` with
    /// no local between the read and the call. On std's parameter the
    /// read would go by type before the walk gets back to this call.
    pub(super) fn field_argument(&mut self, e: &Expr, to: super::To) -> super::To {
        let super::To::Node(m, Some(_)) = to else {
            return to;
        };
        if self.std
            || !types::fn_like(self.cx, e.ty)
            || !super::super::unknown_callees::std_node(self.cx, self.g, m)
            || self
                .field_of(e)
                .and_then(|(d, i)| fn_field_key(self.cx, d, i))
                .is_none()
        {
            return to;
        }
        let n = self.g.node(Node::Conv(self.g.nodes.len() as u32), e.ty);
        self.g.fn_fields.arguments.push(n);
        self.connect(n, to);
        super::To::Node(n, None)
    }

    /// The value of `e`, of unknown origin, flows into node `m`: where from, as far as functions
    /// are concerned.
    pub(super) fn trace_fn(&mut self, e: &Expr, m: usize) {
        if plain(e) || !types::carries_fn(self.cx, e.ty) {
            self.g.fn_fields.plain.insert(m);
            return;
        }
        // What the function called returns crosses with the result.
        if let E::Call {
            callee: Callee::Indirect(f),
            ..
        } = &e.kind
        {
            let kept = call_sites::keeps_result(&self.g.nodes[m]);
            if kept && call_sites::follows_result(self.cx, self.home.library(), f.ty) {
                self.g.fn_fields.plain.insert(m);
                return;
            }
        }
        let key = self
            .field_of(e)
            .and_then(|(d, i)| Some((fn_field_key(self.cx, d, i)?, self.fn_field(d, i)?)));
        match key {
            Some((key, _)) => self.read_fn(m, key),
            None => self.g.fn_fields.loosen(m),
        }
    }

    fn read_fn(&mut self, m: usize, key: FieldKey) {
        let reads = self.g.fn_fields.reads.entry(m).or_default();
        if !reads.contains(&key) {
            reads.push(key);
        }
    }

    /// The pattern `p`, already bound, takes field `index` of a `def`: a local bound to a field of a
    /// function type holds what the field does. `was_loose`: did the local get another value the
    /// graph can't trace?
    pub(super) fn bound_fn(&mut self, l: usize, was_loose: bool, def: DefId, index: u32) {
        let Some(key) = fn_field_key(self.cx, def, index) else {
            return;
        };
        if self.fn_field(def, index).is_none() {
            return;
        }
        if !was_loose {
            self.g.fn_fields.loose.remove(&l);
        }
        self.read_fn(l, key);
    }

    /// The node of the local that `p` binds the whole value to, and whether it gets a value the
    /// graph can't trace.
    pub(super) fn binds(&mut self, p: &Pat) -> Option<(usize, bool)> {
        match &p.kind {
            PatKind::Binding(l, _) => {
                let n = self.local(*l, p.ty);
                Some((n, self.g.fn_fields.loose.contains(&n)))
            }
            PatKind::Some(p) => self.binds(p),
            _ => None,
        }
    }

    /// `x` is seen as a value of type `to`, the same value.
    pub(super) fn seen_as(&mut self, x: &Expr, to: TyId) {
        if x.ty == to || self.g.fn_fields.classes_seen {
            return;
        }
        let class = |t: TyId| {
            let (mut class, mut object) = (false, false);
            self.cx.ty.visit(t, &mut |k| {
                if let TyKind::Adt(d, _) = k {
                    if let DefInfo::Adt(a) = &self.cx.info[d.0 as usize] {
                        let is = a.kind == AdtKind::Class;
                        class |= is;
                        object |= !is && !self.cx.scopes[a.module].is_std;
                    }
                }
            });
            (class, object)
        };
        let (from, into) = (class(x.ty), class(to));
        if (from.0 && into.1 && !from.1) || (from.1 && into.0 && !into.1) {
            self.g.fn_fields.classes_seen = true;
        }
    }

    /// `o[k] = v` in a generic function (`Intrinsic::KeyWrite`): any field may take it.
    pub(super) fn key_write(&mut self, args: &[Expr]) {
        if let Some(v) = args.last() {
            if !plain(v) && types::carries_fn(self.cx, v.ty) {
                self.g.fn_fields.all_open = true;
            }
        }
    }
}

/// Which fields and nodes may hold a function the graph can't trace, once the graph is built.
pub(in crate::ownership::local_async) fn finish(
    cx: &mut Ctx,
    g: &mut Graph,
    below: &FxHashMap<DefId, Vec<DefId>>,
) {
    if g.fn_fields.all_open {
        return;
    }
    outside_bodies(cx, g);
    views(cx, g, below);
    made_from_dynamic(cx, g, below);
    if g.fn_fields.all_open {
        g.fn_fields.containers.clear();
        return;
    }
    g.fn_fields.by_any = any_stores::stored(cx, g, below);
    let puts = records::into_objects(cx, g, &g.fn_fields.viewed_records);
    g.fn_fields.by_any.extend(puts);
    // What is stored in a member of an `any` may be stored in each field of that name.
    let keys: Vec<(FieldKey, usize)> = (g.fn_fields.nodes.iter())
        .map(|(k, &n)| (k.clone(), n))
        .collect();
    for (key, n) in keys {
        let stores: Vec<usize> = g.fn_fields.any_stores_in(&key).collect();
        g.srcs[n].extend(stores.into_iter().map(|s| (s, None)));
    }
    g.fn_fields.open = open_nodes(cx, g);
}

/// Per node: may it hold a function the graph can't trace? One that gets such a value, a parameter
/// that calls the graph doesn't show pass, and whatever these flow into.
fn open_nodes(cx: &Ctx, g: &Graph) -> Vec<bool> {
    let f = &g.fn_fields;
    // The edges forward: along `srcs`, and from a field to what it is read into.
    let mut next: Vec<Vec<usize>> = vec![vec![]; g.nodes.len()];
    for (m, srcs) in g.srcs.iter().enumerate() {
        for &(s, _) in srcs {
            next[s].push(m);
        }
    }
    let mut by_key: FxHashMap<&FieldKey, Vec<usize>> = FxHashMap::default();
    for (&m, keys) in &f.reads {
        for k in keys {
            by_key.entry(k).or_default().push(m);
        }
    }
    let mut work = vec![];
    for (k, into) in by_key {
        if f.is_open_key(k) {
            work.extend(&into);
        }
        for n in f.nodes_of(k) {
            next[n].extend(&into);
        }
    }
    // A direct field argument used to go by type at the std parameter.
    // Keep that answer if a store in a generic literal has no field node.
    if !f.generic_literals.is_empty() {
        for &n in &f.arguments {
            if f.read_into(n)
                .iter()
                .any(|k| f.generic_literals.contains(k))
            {
                work.push(n);
            }
        }
    }
    for (i, node) in g.nodes.iter().enumerate() {
        if matches!(node, Node::Lit(_)) {
            continue;
        }
        // A field nothing is stored in, and a local that only gets `null`, hold nothing.
        let known = matches!(node, Node::FnField(_))
            || f.plain.contains(&i)
            || f.reads.contains_key(&i)
            || !g.srcs[i].is_empty()
            || never_called(cx, g, node);
        if f.loose.contains(&i) || !known || super::dynamic::called_unseen(cx, g, i) {
            work.push(i);
        }
    }
    let mut open = vec![false; g.nodes.len()];
    while let Some(m) = work.pop() {
        if !std::mem::replace(&mut open[m], true) {
            work.extend(&next[m]);
        }
    }
    open
}

/// Is `node` a parameter of a function that nothing calls or uses as a value? Not of a method, static or
/// not, a constructor or a closure: a call of an `any` or through an interface may be one of it.
pub(super) fn never_called(cx: &Ctx, g: &Graph, node: &Node) -> bool {
    let Node::Local(d, l) = node else {
        return false;
    };
    let free = cx.try_fn(*d).is_some_and(|i| i.kind == FnKind::Free);
    free && !g.held.direct.contains_key(d)
        && !g.fn_fields.outside.contains(d)
        && !g.held.referenced.contains(d)
        && matches!(&cx.defs[d.0 as usize], Some(Def::Fn(f))
            if f.self_ty.is_none() && f.params.iter().any(|p| p.local == *l))
}

/// What the program takes a dynamic value as is the object itself: notes the names of the fields of
/// object types ([`FnFields::viewed`]), and the types of records' values.
fn views(cx: &mut Ctx, g: &mut Graph, below: &FxHashMap<DefId, Vec<DefId>>) {
    let of_program = |d: DefId| cx.try_fn(d).is_some_and(|f| !cx.scopes[f.module].is_std);
    let converted = g.fn_fields.converted.iter().filter(|c| of_program(c.0));
    let converted: Vec<(DefId, TyId)> = converted.copied().collect();
    let mut roots = vec![];
    for (d, ty) in converted {
        let of = super::super::instances(cx, g, d, ty);
        roots.extend(of.into_iter().map(|t| (t, Why::at(Span::default()))));
    }
    let (mut seen, mut fns) = (FxHashMap::default(), FxHashMap::default());
    let mut held = types::Dynamic::with_fn_fields();
    types::crossing_fns(cx, &roots, below, &mut seen, &mut fns, &mut held);
    let names = held
        .fn_fields
        .into_iter()
        .filter_map(|(key, ..)| match key {
            FieldKey::Name(name) => Some(name),
            FieldKey::Class(..) => None,
        });
    let dynamic = held.fields.into_iter().map(|(name, _)| name);
    for name in names.chain(dynamic) {
        let node = g.dyn_fields.get(&FieldKey::Name(name.clone())).copied();
        g.fn_fields.viewed.insert(name, node);
    }
    let values = |t: &TyId| crate::body::lazy_std::record_args(cx, *t).map(|(_, values)| values);
    g.fn_fields.viewed_records = seen.keys().filter_map(values).collect();
}

/// An object made from a dynamic value (`x as Options`, with `x: any`) holds what that value did:
/// the fields it has, and those of the objects in it, are open.
fn made_from_dynamic(cx: &mut Ctx, g: &mut Graph, below: &FxHashMap<DefId, Vec<DefId>>) {
    let converted = std::mem::take(&mut g.fn_fields.converted);
    let mut roots = vec![];
    for (d, ty) in converted {
        for t in super::super::instances(cx, g, d, ty) {
            if types::mentions_param(cx, t) {
                g.fn_fields.all_open = true;
                return;
            }
            roots.push((t, Why::at(Span::default())));
        }
    }
    let (mut seen, mut fns) = (FxHashMap::default(), FxHashMap::default());
    let mut held = types::Dynamic::with_fn_fields();
    types::crossing_fns(cx, &roots, below, &mut seen, &mut fns, &mut held);
    if !g.fn_fields.containers.is_empty() {
        for t in seen.keys() {
            if let TyKind::Adt(d, _) = cx.ty.kind(*t) {
                if let DefInfo::Adt(a) = &cx.info[d.0 as usize] {
                    for f in &a.fields {
                        g.fn_fields.containers.remove(&f.name);
                    }
                }
            }
        }
    }
    for (key, ..) in held.fn_fields {
        g.fn_fields.open_keys.insert(key);
    }
}

/// The initializers of module constants and of class fields, which the graph does not walk: a
/// field that one stores a function of unknown origin in is open, and so is a parameter one
/// passes such a function to. A closure written there is no closure of a function body.
fn outside_bodies(cx: &Ctx, g: &mut Graph) {
    let mut out = Outside { cx, g };
    for i in crate::body::lazy_std::walked(cx, cx.info.len()) {
        match &cx.info[i] {
            DefInfo::Global(gi) => gi.init.iter().for_each(|e| walk::expr(e, &mut out)),
            DefInfo::Adt(a) if !cx.scopes[a.module].is_std => {
                let own = (a.fields.iter().enumerate())
                    .filter_map(|(k, f)| Some((k, f.default.as_ref()?)));
                let redefined =
                    (a.redefined.iter()).filter_map(|r| Some((r.field, r.init.as_ref()?)));
                for (k, e) in own.chain(redefined) {
                    if let Some(f) = a.fields.get(k).filter(|f| {
                        a.kind == AdtKind::Class && super::super::elements::container(cx, f.ty)
                    }) {
                        out.g.fn_fields.containers.insert(f.name.clone());
                    }
                    out.stored(DefId(i as u32), k as u32, e);
                    walk::expr(e, &mut out);
                }
            }
            _ => {}
        }
    }
    for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
        if let Some(Def::Global(gd)) = &cx.defs[i] {
            walk::expr(&gd.init, &mut out);
        }
    }
}

struct Outside<'a, 'm> {
    cx: &'a Ctx<'m>,
    g: &'a mut Graph,
}

impl Outside<'_, '_> {
    /// `e` is stored in field `index` of a `def`.
    fn stored(&mut self, def: DefId, index: u32, e: &Expr) {
        if !known(e) {
            if let Some(key) = fn_field_key(self.cx, def, index) {
                self.g.fn_fields.open_keys.insert(key);
            }
        }
    }

    /// `args` are passed to `callee` (none: not known).
    fn passed(&mut self, callee: Option<DefId>, args: &[Expr]) {
        self.g.fn_fields.outside.extend(callee);
        let gives = |a: &&Expr| {
            let dynamic = types::is_dynamic(self.cx, a.ty);
            !known(a) && (dynamic || types::fn_like(self.cx, a.ty))
        };
        if !args.iter().any(|a| gives(&a)) {
            return;
        }
        let Some((d, f)) = callee.and_then(|d| match &self.cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) => Some((d, f)),
            _ => None,
        }) else {
            self.g.fn_fields.all_open = true;
            return;
        };
        for p in &f.params {
            if let Some(&n) = self.g.ids.get(&Node::Local(d, p.local)) {
                self.g.fn_fields.loose.insert(n);
            }
        }
    }
}

/// Is `e` a function the graph needs no trace of: a closure written there, or [`plain`]?
fn known(e: &Expr) -> bool {
    match &e.kind {
        E::Closure(_) => true,
        E::WrapSome(x) | E::Cast(x) | E::ToDyn { expr: x, .. } => known(x),
        _ => plain(e),
    }
}

impl Visit for Outside<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::AdtLit { def, fields, .. } => {
                (fields.iter().enumerate()).for_each(|(i, x)| self.stored(*def, i as u32, x))
            }
            E::Assign { place, value } if !known(value) && types::fn_like(self.cx, value.ty) => {
                if !matches!(place.kind, E::Local(..)) {
                    self.g.fn_fields.all_open = true;
                }
            }
            E::New { def, args, .. } => {
                let ctor = self.cx.adt(*def).and_then(|a| a.ctor);
                // With no constructor there are no arguments.
                self.passed(ctor, args);
            }
            E::Call { callee, args } => match callee {
                // (One that never runs is passed nothing.)
                Callee::Def(d, _) if crate::body::lazy_std::left_unchecked(self.cx, *d) => {}
                Callee::Def(d, _) => self.passed(Some(*d), args),
                Callee::Intrinsic(_) => {}
                _ => self.passed(None, args),
            },
            E::FnRef(d, _) => _ = self.g.fn_fields.outside.insert(*d),
            _ => {}
        }
    }
}

impl Graph {
    fn function_field(&mut self, key: FieldKey, ty: TyId) -> usize {
        if let Some(&n) = self.fn_fields.nodes.get(&key) {
            return n;
        }
        let k = self.fn_fields.nodes.len() as u32;
        let n = self.node(Node::FnField(k), ty);
        self.seeds.push((n, STORED, None));
        self.fn_fields.nodes.insert(key, n);
        n
    }
}

/// A literal with getters has its own interface. A read calls the
/// closure in the getter's slot. Join its return to the read once all
/// bodies have been walked, whichever of them comes first.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Getters {
    pub(super) results: FxHashMap<(DefId, u32), usize>,
    pub(super) reads: Vec<((DefId, u32), super::To)>,
}

impl Walk<'_, '_> {
    pub(super) fn literal_getters(&mut self, ty: TyId, value: &Expr) {
        let E::AdtLit { def, fields, .. } = &value.kind else {
            return;
        };
        let TyKind::Dyn(id, _) = *self.cx.ty.kind(ty) else {
            return;
        };
        if !self.cx.literal_ifaces.contains(&id) {
            return;
        }
        let DefInfo::Iface(iface) = &self.cx.info[id.0 as usize] else {
            return;
        };
        let Some(a) = self.cx.adt(*def) else { return };
        let getters = iface
            .methods
            .iter()
            .enumerate()
            .filter(|(_, m)| m.is_getter && types::fn_like(self.cx, m.ret));
        let slots: FxHashMap<_, _> = getters.map(|(i, m)| (m.name.as_str(), i as u32)).collect();
        if slots.is_empty() {
            return;
        }
        for (f, e) in a.fields.iter().zip(fields) {
            if let (E::Closure(c), Some(&slot)) = (&e.kind, slots.get(f.name.as_str())) {
                let r = self.ret_node(*c);
                self.g.getters.results.insert((id, slot), r);
            }
        }
    }

    pub(super) fn read_getter(&mut self, recv: TyId, slot: u32, ty: TyId, to: super::To) {
        if let TyKind::Dyn(id, _) = *self.cx.ty.kind(recv) {
            if types::fn_like(self.cx, ty) && self.cx.literal_ifaces.contains(&id) {
                self.g.getters.reads.push(((id, slot), to));
            }
        }
    }
}
