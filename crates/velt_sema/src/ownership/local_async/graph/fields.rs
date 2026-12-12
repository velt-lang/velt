//! Fields of a dynamic type (`any`, `unknown`) in the flow graph (#4688): what the program stores
//! in one, under the field's name, has a node ([`Node::DynField`]). An object of a class with such
//! a field that crosses takes it along (`types::crossing_fns`), and not everything
//! the program made dynamic.
//!
//! A store whose value the graph can't trace leaves a field open to everything made dynamic
//! ([`untraced_field`]). One that copies a field (`m.data = this.data`, `m.data ??= 1`, a spread)
//! is traced: the value comes from that field's node ([`Walk::trace`]).

use crate::defs::DefInfo;
use velt_common::Span;

use crate::hir::{Callee, DefId, Expr, ExprKind as E, Intrinsic, Lit, LocalId, TyKind};

use super::super::{containers, types, unknown_callees};
use super::{Graph, Node, To, UntypedCall, Walk, STORE, STORED};

/// A store in a member of an `any`, `x.key = v`.
pub(in crate::ownership::local_async) struct AnyStore {
    /// The key, if it is known.
    pub key: Option<String>,
    /// The nodes of `v` and of `x`.
    pub value: usize,
    pub object: usize,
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
        if let Some(&n) = self.g.dyn_fields.get(&f.name) {
            return Some(n);
        }
        let k = self.g.dyn_fields.len() as u32;
        let n = self.g.node(Node::DynField(k), f.ty);
        self.g.seeds.push((n, STORED, None));
        self.g.dyn_fields.insert(f.name.clone(), n);
        Some(n)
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
                library: self.library,
            });
            self.g.any_stores.push(AnyStore {
                key,
                value: n,
                object: callee,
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
            false => self.mark_opaque(m),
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
                (Intrinsic::AnyTo | Intrinsic::AnyToExact, [x]) => {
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

    /// The result of the call `e` of `f`, a function of std the graph follows into, goes to `to`.
    pub(super) fn std_result(&mut self, e: &Expr, f: DefId, args: &[Expr], to: To) {
        let Some(info) = self.cx.try_fn(f) else {
            return;
        };
        let (ret, std) = (info.ret, self.cx.scopes[info.module].is_std);
        if !std {
            return;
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
        if types::fn_like(self.cx, e.ty) && types::mentions_param(self.cx, ret) {
            self.unknown(e, to);
        }
    }

    /// The module constant or variable `d`, read by `e`.
    pub(super) fn global(&mut self, e: &Expr, d: DefId, to: To) {
        if types::is_dynamic(self.cx, e.ty) {
            let n = self.g.node(Node::Global(d), e.ty);
            self.connect(n, to);
        }
        self.unknown(e, to);
    }

    /// `value` is stored in `place`, no local.
    pub(super) fn store(&mut self, place: &Expr, value: &Expr) {
        let node = match (&place.kind, self.dyn_place(place)) {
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
            Some(n) if !self.std || matches!(value.kind, E::ToDyn { .. }) => {
                self.value(value, To::Node(n, None))
            }
            _ => self.value(value, STORE),
        }
    }

    /// `e` takes `x`, a value of a dynamic type, as another type: the same value, if that is a
    /// dynamic one, or an object it holds.
    pub(super) fn converted(&mut self, e: &Expr, x: &Expr, to: To) {
        let dynamic = |t| types::is_dynamic(self.cx, t);
        let fields = match self.cx.ty.kind(e.ty) {
            TyKind::Adt(d, _) if !self.std => match &self.cx.info[d.0 as usize] {
                DefInfo::Adt(a) => (0..a.fields.len() as u32)
                    .filter_map(|i| self.dyn_field(*d, i))
                    .collect(),
                _ => vec![],
            },
            _ => vec![],
        };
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

impl Graph {
    /// The values stored in a member of an `any` that may be the field `name`.
    pub(in crate::ownership::local_async) fn any_stores_in(&self, name: &str) -> Vec<usize> {
        let named = |s: &&AnyStore| s.key.as_ref().is_none_or(|k| k == name);
        (self.any_stores.iter().filter(named))
            .map(|s| s.value)
            .collect()
    }
}

/// What is stored in a member of an `any` may be stored in each field of that name.
pub(super) fn finish(g: &mut Graph) {
    let fields: Vec<(String, usize)> = g.dyn_fields.iter().map(|(k, &n)| (k.clone(), n)).collect();
    for (name, n) in fields {
        let stores = g.any_stores_in(&name);
        g.srcs[n].extend(stores.into_iter().map(|s| (s, None)));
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
        // What a function of std gives is judged where it is called ([`Walk::std_result`]).
        if matches!(g.nodes[m], Node::Ret(_)) && unknown_callees::std_node(cx, g, m) {
            continue;
        }
        let given = g.given.contains(&m);
        let seed = match g.nodes[m] {
            _ if given => false,
            // A field nothing is stored in.
            Node::DynField(_) => false,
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
