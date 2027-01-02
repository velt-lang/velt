//! The walk of a body that groups its containers ([`super`]). An expression that may be a container
//! is taken in one of three ways: [`Flow::group`] where its container goes to a place the walk
//! knows, [`Flow::read`] where it is only looked at, and [`Flow::escapes`] anywhere else.

use rustc_hash::FxHashMap;
use velt_common::Span;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{
    Arm, Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Pat, PatKind,
    Stmt, StmtKind as S, TyId, TyKind,
};
use crate::ownership::local_async::graph::{field_key, Graph, Node};
use crate::ownership::local_async::types;
use crate::ownership::local_closures::walk;

use super::{followed, reads_element, std_type, Containers, Place};

/// The nodes of the conversions into a dynamic type, by function and place.
pub(super) type Conversions = FxHashMap<(DefId, Span), Vec<usize>>;

pub(super) struct Flow<'a, 'm> {
    pub cx: &'a Ctx<'m>,
    pub g: &'a Graph,
    pub c: &'a mut Containers,
    conversions: &'a Conversions,
    /// The function walked; none for a field's initializer.
    pub of: Option<(DefId, &'a FnDef)>,
}

/// The body of the function `of`; `unseen`: calls the walk doesn't see may reach it.
pub(super) fn function(
    cx: &Ctx,
    g: &Graph,
    c: &mut Containers,
    conversions: &Conversions,
    of: (DefId, &FnDef),
    unseen: bool,
) {
    let (d, f) = of;
    let mut w = Flow {
        cx,
        g,
        c,
        conversions,
        of: Some(of),
    };
    if unseen || f.is_async || f.is_generator {
        let k = w.c.place(Place::Ret(d));
        w.c.escape(k);
    }
    if unseen {
        // Not a closure's captures, which are the variables it captured ([`Flow::captures`]).
        let captured = |l: LocalId| f.captures.iter().any(|c| c.inner == l);
        // Nor a part of the container a call of std's is on, whose group it is in.
        let known = |l: LocalId| captured(l) || super::calls::is_part(g, d, l);
        for p in f.params.iter().filter(|p| !known(p.local)) {
            if let Some(k) = w.local(p.local) {
                w.c.escape(k);
            }
        }
    }
    if let Some(v) = w.block(&f.body.block) {
        w.returned(v);
    }
}

/// A global may write into a field outside a function or make a container escape.
pub(super) fn global(
    cx: &Ctx,
    g: &Graph,
    c: &mut Containers,
    conversions: &Conversions,
    value: &Expr,
) {
    Flow {
        cx,
        g,
        c,
        conversions,
        of: None,
    }
    .escapes(value);
}

/// The initializers of the fields of type `d`.
pub(super) fn initializers(
    cx: &Ctx,
    g: &Graph,
    c: &mut Containers,
    conversions: &Conversions,
    d: DefId,
) {
    let DefInfo::Adt(def) = &cx.info[d.0 as usize] else {
        return;
    };
    if std_type(cx, d) {
        return;
    }
    let mut w = Flow {
        cx,
        g,
        c,
        conversions,
        of: None,
    };
    let inherited = (def.redefined.iter()).filter_map(|i| Some((i.field, i.init.as_ref()?)));
    let own = def.fields.iter().enumerate();
    let own = own.filter_map(|(i, f)| f.default.as_ref().map(|v| (i, v)));
    for (i, v) in own.chain(inherited) {
        match def.fields.get(i) {
            Some(f) if w.follows(f.ty) => {
                let k = w.c.place(Place::Field(f.name.clone()));
                w.put(k, v);
            }
            _ => w.escapes(v),
        }
    }
}

impl Flow<'_, '_> {
    pub(super) fn follows(&self, t: TyId) -> bool {
        followed(self.cx, t)
            || (!self.g.fn_fields.containers.is_empty()
                && super::super::elements::container(self.cx, t))
    }

    /// The group of the containers in local `l`, if it may hold one.
    fn local(&mut self, l: LocalId) -> Option<usize> {
        let (d, f) = self.of?;
        let ty = f.body.locals[l.0 as usize].ty;
        self.follows(ty).then(|| self.c.place(Place::Local(d, l)))
    }

    /// A group of containers from somewhere unknown.
    pub fn unknown(&mut self) -> usize {
        let k = self.c.fresh();
        self.c.escape(k);
        k
    }

    /// The statements of `b`; gives its value.
    fn block<'b>(&mut self, b: &'b Block) -> Option<&'b Expr> {
        for s in &b.stmts {
            self.stmt(s);
        }
        b.value.as_deref()
    }

    /// A block whose value is dropped.
    fn run(&mut self, b: &Block) {
        if let Some(v) = self.block(b) {
            self.read(v);
        }
    }

    fn returned(&mut self, v: &Expr) {
        match self.of {
            Some((d, f)) if self.follows(f.ret) => {
                let k = self.c.place(Place::Ret(d));
                self.put(k, v);
            }
            _ => self.escapes(v),
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Let { local, init } => {
                if let Some(v) = init {
                    match self.local(*local) {
                        Some(k) => self.put(k, v),
                        None => self.escapes(v),
                    }
                }
            }
            S::LetPat { pat, init } => {
                let k = self.matched(init);
                self.bind(pat, k);
            }
            S::Expr(e) => self.read(e),
            S::Return(e) => {
                if let Some(e) = e {
                    self.returned(e);
                }
            }
            S::If { cond, then, els } => {
                self.read(cond);
                self.run(then);
                if let Some(b) = els {
                    self.run(b);
                }
            }
            S::While {
                cond, body, step, ..
            } => {
                self.read(cond);
                self.run(body);
                if let Some(e) = step {
                    self.read(e);
                }
            }
            S::ForOf {
                binding,
                iter,
                body,
                ..
            } => {
                let k = self.matched(iter);
                self.bind(binding, k);
                self.run(body);
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.run(body);
                if let Some((l, b)) = catch {
                    if let Some(k) = l.and_then(|l| self.local(l)) {
                        self.c.escape(k);
                    }
                    self.run(b);
                }
                if let Some(b) = finally {
                    self.run(b);
                }
            }
            S::Break(_) | S::Continue(_) => {}
            S::Block(b) => self.run(b),
        }
    }

    /// `e` is taken apart by patterns: the group of the container it is, or is an element of.
    fn matched(&mut self, e: &Expr) -> Option<usize> {
        if let Some(k) = self.element(e) {
            return Some(k);
        }
        if self.follows(e.ty) {
            return Some(self.group(e));
        }
        self.escapes(e);
        None
    }

    /// The bindings of `p`, matching a container of group `k` or an element of one, or (none)
    /// another value.
    fn bind(&mut self, p: &Pat, k: Option<usize>) {
        match &p.kind {
            PatKind::Binding(l, _) => self.bind_local(*l, k),
            PatKind::Variant { args, .. } | PatKind::Tuple(args) | PatKind::Or(args) => {
                args.iter().for_each(|a| self.bind(a, k))
            }
            PatKind::Adt { fields } => {
                for (i, a) in fields {
                    let k = self.field_of(p.ty, *i);
                    self.bind(a, k);
                }
            }
            PatKind::Array { elems, rest } => {
                elems.iter().for_each(|a| self.bind(a, k));
                if let Some(l) = rest {
                    self.bind_local(*l, k);
                }
            }
            PatKind::Some(a) => self.bind(a, k),
            PatKind::Wildcard | PatKind::Lit(_) | PatKind::None | PatKind::InstanceOf(_) => {}
        }
    }

    fn bind_local(&mut self, l: LocalId, k: Option<usize>) {
        if let Some(n) = self.local(l) {
            match k {
                Some(k) => self.c.join(k, n),
                None => self.c.escape(n),
            }
        } else if let Some((d, f)) = self.of {
            if types::is_dynamic(self.cx, f.body.locals[l.0 as usize].ty) {
                let Some(k) = k else {
                    self.c.mixed.insert((d, l));
                    return;
                };
                // Elements of two containers (a pattern with alternatives) are of both.
                match self.c.elems.get(&(d, l)) {
                    Some(&old) => self.c.join(old, k),
                    None => {
                        self.c.elems.insert((d, l), k);
                    }
                }
            }
        }
    }

    /// The group of the containers in field `index` of a value of type `t`, if that field may hold
    /// one and is the program's.
    fn field_of(&mut self, t: TyId, index: u32) -> Option<usize> {
        let mut t = t;
        while let TyKind::Option(x, _) | TyKind::Shared(x) = self.cx.ty.kind(t) {
            t = *x;
        }
        let TyKind::Adt(d, _) = self.cx.ty.kind(t) else {
            // A field of an interface or a type parameter: one the walk can't name.
            self.c.by_key = true;
            return None;
        };
        if std_type(self.cx, *d) {
            return None;
        }
        let DefInfo::Adt(a) = &self.cx.info[d.0 as usize] else {
            return None;
        };
        let f = a.fields.get(index as usize)?;
        self.follows(f.ty)
            .then(|| self.c.place(Place::Field(f.name.clone())))
    }

    /// The group of the container `e` is, evaluated.
    pub fn group(&mut self, e: &Expr) -> usize {
        let k = self.group_of(e);
        if reads_element(self.cx, e) {
            self.read_at(e, k);
        }
        k
    }

    /// `e` reads an element of a container of group `k`.
    fn read_at(&mut self, e: &Expr, k: usize) {
        let Some((d, _)) = self.of else {
            return;
        };
        // Generic or repeated code may have two expressions in one place.
        match self.c.reads.get(&(d, e.span)) {
            Some(&old) => self.c.join(old, k),
            None => {
                self.c.reads.insert((d, e.span), k);
            }
        }
    }

    fn group_of(&mut self, e: &Expr) -> usize {
        match &e.kind {
            E::Local(l, _) => match self.local(*l) {
                Some(k) => k,
                None => self.unknown(),
            },
            E::Field { base, index, .. } => {
                if matches!(self.cx.ty.kind(base.ty), TyKind::Tuple(_)) {
                    return self.part(base);
                }
                self.escapes(base);
                match self.field_of(base.ty, *index) {
                    Some(k) => k,
                    None => self.unknown(),
                }
            }
            E::Index { base, index, .. } => {
                self.read(index);
                self.part(base)
            }
            E::WrapSome(x)
            | E::UnwrapSome(x, _)
            | E::UnwrapVariant { expr: x, .. }
            | E::Cast(x)
            | E::Upcast(x)
            | E::Downcast(x) => self.part(x),
            // An assignment gives its destination's new value back. A write
            // through that result is a write through the destination too.
            E::Assign { place, value } if self.follows(place.ty) => {
                let k = self.group(place);
                self.put(k, value);
                k
            }
            E::Block(b) => match self.block(b) {
                Some(v) => self.part(v),
                None => self.c.fresh(),
            },
            E::If { .. } | E::Logical { .. } | E::Match { .. } => {
                let k = self.c.fresh();
                self.branches(e, &mut |w, v| w.put(k, v));
                k
            }
            E::ArrayLit(xs) | E::Tuple(xs) | E::Variant { args: xs, .. } => {
                let k = self.c.fresh();
                xs.iter().for_each(|x| self.put(k, x));
                k
            }
            E::New { def, args, .. } if self.collection(*def) => {
                let k = self.c.fresh();
                args.iter().for_each(|x| self.put(k, x));
                k
            }
            E::Call { callee, args } => self.call(e, callee, args),
            E::Lit(_) | E::ConstArray(_) => self.c.fresh(),
            _ => {
                self.parts(e);
                self.unknown()
            }
        }
    }

    fn collection(&self, d: DefId) -> bool {
        std_type(self.cx, d)
            && matches!(&self.cx.info[d.0 as usize], DefInfo::Adt(a)
                if matches!(a.name.as_str(), "Map" | "Set" | "Record"))
    }

    /// [`Self::group`] of a part of a container's expression; one that is no container gives
    /// something unknown.
    fn part(&mut self, e: &Expr) -> usize {
        if self.follows(e.ty) {
            return self.group(e);
        }
        self.escapes(e);
        match (&e.kind, self.cx.ty.kind(e.ty)) {
            (E::Lit(_), _) | (_, TyKind::Never) => self.c.fresh(),
            _ => self.unknown(),
        }
    }

    /// The values the branches of `e` (an `if`, a `match`, `a ?? b`) give, each to `f`.
    fn branches(&mut self, e: &Expr, f: &mut dyn FnMut(&mut Self, &Expr)) {
        match &e.kind {
            E::If { cond, then, els } => {
                self.read(cond);
                f(self, then);
                f(self, els);
            }
            E::Logical { lhs, rhs, .. } => {
                f(self, lhs);
                f(self, rhs);
            }
            E::Match { scrutinee, arms } => {
                let k = self.matched(scrutinee);
                for Arm { pat, guard, body } in arms {
                    self.bind(pat, k);
                    if let Some(g) = guard {
                        self.read(g);
                    }
                    f(self, body);
                }
            }
            _ => {}
        }
    }

    /// `v` is put in the containers of group `k`, or (a container) is one of them.
    pub fn put(&mut self, k: usize, v: &Expr) {
        if self.follows(v.ty) {
            let x = self.group(v);
            return self.c.join(k, x);
        }
        // The default argument of a map constructor is an empty array of pairs.
        if matches!(&v.kind, E::ArrayLit(xs) if xs.is_empty()) {
            return;
        }
        if !self.g.fn_fields.containers.is_empty() && types::fn_like(self.cx, v.ty) {
            let node = match v.kind {
                E::Closure(c) => self.g.ids.get(&Node::Lit(c)).copied(),
                E::Local(l, _) => self
                    .of
                    .and_then(|(d, _)| self.g.ids.get(&Node::Local(d, l)).copied()),
                E::FnRef(..) | E::Lit(_) => return,
                _ => None,
            };
            self.escapes(v);
            return self.put_node(k, node);
        }
        if !types::is_dynamic(self.cx, v.ty) {
            if !self.g.fn_fields.containers.is_empty() && types::carries_fn(self.cx, v.ty) {
                self.c.escape(k);
            }
            return self.escapes(v);
        }
        if let Some(x) = self.element(v) {
            return self.c.join(k, x);
        }
        match &v.kind {
            E::Local(l, _) => self.put_local(k, *l),
            E::ToDyn { expr: x, .. } => {
                if matches!(x.kind, E::Lit(_)) {
                    return;
                }
                self.escapes(x);
                let nodes = self
                    .of
                    .and_then(|(d, _)| self.conversions.get(&(d, v.span)));
                match nodes {
                    Some(nodes) => self.c.put.extend(nodes.iter().map(|&n| (k, n))),
                    None => self.c.escape(k),
                }
            }
            E::WrapSome(x) | E::UnwrapSome(x, _) | E::Cast(x) | E::Upcast(x) | E::Downcast(x)
                if types::is_dynamic(self.cx, x.ty) =>
            {
                self.put(k, x)
            }
            E::If { .. } | E::Logical { .. } | E::Match { .. } => {
                self.branches(v, &mut |w, x| w.put(k, x))
            }
            E::Block(b) => {
                if let Some(x) = self.block(b) {
                    self.put(k, x);
                }
            }
            E::Lit(_) => {}
            E::Field { base, index, .. } => {
                self.escapes(base);
                let node = self.dynamic_field(base.ty, *index);
                self.put_node(k, node);
            }
            E::Call { callee, args } => self.put_call(k, v, callee, args),
            _ => {
                self.parts(v);
                self.c.escape(k);
            }
        }
    }

    /// Local `l`, of a dynamic type, is put in the containers of group `k`.
    fn put_local(&mut self, k: usize, l: LocalId) {
        let Some((d, _)) = self.of else {
            return self.c.escape(k);
        };
        let node = self.g.ids.get(&Node::Local(d, l)).copied();
        let Some(&x) = self.c.elems.get(&(d, l)) else {
            return self.put_node(k, node);
        };
        // An element of a container, and what else is assigned to the local.
        self.c.join(k, x);
        let g = self.g;
        for &(s, _) in node.map(|n| g.srcs[n].as_slice()).unwrap_or(&[]) {
            let given =
                matches!(g.nodes[s], Node::Arg(..)) && node.is_some_and(|n| g.given.contains(&n));
            if !given && !matches!(g.nodes[s], Node::Scrut(_)) {
                self.c.put.push((k, s));
            }
        }
    }

    /// The value of node `n` is put in the containers of group `k`; without one, anything may be.
    pub fn put_node(&mut self, k: usize, n: Option<usize>) {
        match n {
            Some(n) => self.c.put.push((k, n)),
            None => self.c.escape(k),
        }
    }

    /// The node of what the program stores in field `index`, of a dynamic type, of a value of type
    /// `t`.
    fn dynamic_field(&self, t: TyId, index: u32) -> Option<usize> {
        let TyKind::Adt(d, _) = self.cx.ty.kind(t) else {
            return None;
        };
        if std_type(self.cx, *d) {
            return None;
        }
        self.g.field_node(&field_key(self.cx, *d, index)?)
    }

    /// The group whose container `e`, of a dynamic type, reads an element of, evaluated; none if
    /// it reads none (and isn't evaluated).
    fn element(&mut self, e: &Expr) -> Option<usize> {
        let k = self.element_of(e)?;
        self.read_at(e, k);
        Some(k)
    }

    fn element_of(&mut self, e: &Expr) -> Option<usize> {
        if !types::is_dynamic(self.cx, e.ty) {
            return None;
        }
        match &e.kind {
            E::Index { base, index, .. } if self.follows(base.ty) => {
                self.read(index);
                Some(self.group(base))
            }
            E::Field { base, .. }
                if matches!(self.cx.ty.kind(base.ty), TyKind::Tuple(_))
                    && self.follows(base.ty) =>
            {
                Some(self.group(base))
            }
            E::Call {
                callee: Callee::Def(f, _),
                args,
            } => self.std_element(*f, args),
            E::Call {
                callee:
                    Callee::Intrinsic(
                        Intrinsic::ArrayPop | Intrinsic::ArrayRemove | Intrinsic::ArrayTake,
                    ),
                args,
            } if reads_element(self.cx, e) => {
                args[1..].iter().for_each(|a| self.read(a));
                Some(self.group(&args[0]))
            }
            _ => None,
        }
    }

    /// `e`'s value is only looked at, or dropped.
    pub fn read(&mut self, e: &Expr) {
        match self.follows(e.ty) {
            true => {
                self.group(e);
            }
            false => self.escapes(e),
        }
    }

    /// `e`'s value goes somewhere the walk doesn't follow.
    pub fn escapes(&mut self, e: &Expr) {
        if self.follows(e.ty) {
            let k = self.group(e);
            return self.c.escape(k);
        }
        if self.element(e).is_none() {
            self.parts(e);
        }
    }

    /// The parts of `e`, which is no container the walk follows.
    fn parts(&mut self, e: &Expr) {
        match &e.kind {
            E::Block(b) => {
                if let Some(v) = self.block(b) {
                    self.escapes(v);
                }
            }
            E::Closure(c) => self.captures(*c),
            E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
                self.assign(place, value)
            }
            E::If { .. } | E::Logical { .. } | E::Match { .. } => {
                self.branches(e, &mut |w, v| w.escapes(v))
            }
            E::Index { base, index, .. } => {
                self.read(base);
                self.read(index);
            }
            E::Field { base, .. } => self.read(base),
            E::Unary { expr, .. } => self.read(expr),
            E::Binary { lhs, rhs, .. } => {
                self.read(lhs);
                self.read(rhs);
            }
            E::AdtLit { def, fields, .. } => {
                let cx = self.cx;
                let info = match &cx.info[def.0 as usize] {
                    DefInfo::Adt(a) if !std_type(cx, *def) => a.fields.as_slice(),
                    _ => &[],
                };
                for (i, x) in fields.iter().enumerate() {
                    match info.get(i) {
                        Some(f) if self.follows(f.ty) => {
                            let k = self.c.place(Place::Field(f.name.clone()));
                            self.put(k, x);
                        }
                        _ => self.escapes(x),
                    }
                }
            }
            E::New { def, args, .. } => {
                let ctor = match &self.cx.info[def.0 as usize] {
                    DefInfo::Adt(a) if !std_type(self.cx, *def) => a.ctor,
                    _ => None,
                };
                self.pass(ctor, args);
            }
            E::Call { callee, args } => {
                self.call(e, callee, args);
            }
            _ => walk::children(e, &mut |x| self.escapes(x)),
        }
    }

    fn assign(&mut self, place: &Expr, value: &Expr) {
        if self.follows(place.ty) {
            let k = self.group(place);
            return self.put(k, value);
        }
        match &place.kind {
            E::Index { base, index, .. } if self.follows(base.ty) => {
                self.read(index);
                let k = self.group(base);
                self.put(k, value);
            }
            E::Field { base, .. } if self.follows(base.ty) => {
                let k = self.group(base);
                self.put(k, value);
            }
            _ => {
                self.parts(place);
                self.escapes(value);
            }
        }
    }

    /// A closure's captured locals are the variables it captured.
    fn captures(&mut self, c: DefId) {
        let cx = self.cx;
        let (Some(Def::Fn(f)), Some((d, outer))) = (&cx.defs[c.0 as usize], self.of) else {
            return;
        };
        for cap in &f.captures {
            let ty = f.body.locals[cap.inner.0 as usize].ty;
            let outer_ty = outer.body.locals[cap.outer.0 as usize].ty;
            if self.follows(ty) || self.follows(outer_ty) {
                let i = self.c.place(Place::Local(c, cap.inner));
                let o = self.c.place(Place::Local(d, cap.outer));
                self.c.join(i, o);
            }
        }
    }
}
