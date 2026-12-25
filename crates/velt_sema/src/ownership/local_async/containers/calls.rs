//! Calls, in the walk that groups containers ([`super::flow`]).

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind, Intrinsic, LocalId, TyId, TyKind};
use crate::ownership::local_async::graph::{Graph, Node};
use crate::ownership::local_async::types;

use super::flow::Flow;
use super::intrinsics::{on_container, OnContainer};
use super::{followed, Place};

/// What a function of std does with the container it is called on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Does {
    /// Reads it, or takes from it; a container it gives has the same elements.
    Reads,
    /// Gives an element of it.
    Element,
    /// Puts its other arguments in it, or in the copy it gives.
    Puts,
    /// Gives a container of what its callback makes.
    Makes,
}

impl Flow<'_, '_> {
    /// The arguments of a call of `callee`, a function of the program, go into its parameters.
    pub fn pass(&mut self, callee: Option<DefId>, args: &[Expr]) {
        let cx = self.cx;
        let params: Option<Vec<(LocalId, TyId)>> =
            callee.and_then(|g| match &cx.defs[g.0 as usize] {
                Some(Def::Fn(f)) if f.params.len() >= args.len() => {
                    let skip = f.params.len() - args.len();
                    let local = |l: LocalId| (l, f.body.locals[l.0 as usize].ty);
                    Some(f.params[skip..].iter().map(|p| local(p.local)).collect())
                }
                _ => None,
            });
        for (i, a) in args.iter().enumerate() {
            match (callee, params.as_ref().map(|p| p[i])) {
                (Some(g), Some((l, ty))) if followed(cx, ty) => {
                    let k = self.c.place(Place::Local(g, l));
                    self.put(k, a);
                }
                _ => self.escapes(a),
            }
        }
    }

    /// The call `e`; the group of the container it gives, if it gives one.
    pub fn call(&mut self, e: &Expr, callee: &Callee, args: &[Expr]) -> usize {
        match callee {
            Callee::Def(g, _) => {
                if let Some(k) = self.std_call(*g, args) {
                    return k;
                }
                // A record literal with a static shape holds the values of its slot array.
                if let ([_, slots], true) = (args, shaped_literal(self.cx, *g)) {
                    if followed(self.cx, slots.ty) {
                        return self.group(slots);
                    }
                }
                match &self.cx.defs[g.0 as usize] {
                    Some(Def::Fn(f)) if !is_std(self.cx, *g) => {
                        self.pass(Some(*g), args);
                        if followed(self.cx, f.ret) && !f.is_async {
                            return self.c.place(Place::Ret(*g));
                        }
                    }
                    _ => {
                        args.iter().for_each(|a| self.escapes(a));
                        // One of std's that gets nothing with a function gives an empty one
                        // (`channel<unknown[]>()`).
                        if is_std(self.cx, *g)
                            && !args.iter().any(|a| types::carries_fn(self.cx, a.ty))
                        {
                            return self.c.fresh();
                        }
                    }
                }
            }
            Callee::Intrinsic(i) => return self.intrinsic(e, *i, args),
            Callee::Indirect(f) => {
                self.escapes(f);
                args.iter().for_each(|a| self.escapes(a));
            }
            Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
                args.iter().for_each(|a| self.escapes(a));
                self.property(callee, args);
            }
        }
        self.unknown()
    }

    /// A getter of an interface reads a property by its name: a field so named of an object it may
    /// be called on.
    fn property(&mut self, callee: &Callee, args: &[Expr]) {
        let (iface, slot) = match (callee, args) {
            (Callee::ParamMethod { iface, slot, .. }, [_]) => (*iface, *slot),
            (Callee::Dyn { slot, .. }, [r]) => match self.cx.ty.kind(r.ty) {
                TyKind::Dyn(d, _) => (*d, *slot),
                _ => return,
            },
            _ => return,
        };
        let DefInfo::Iface(i) = &self.cx.info[iface.0 as usize] else {
            return;
        };
        if let Some(m) = i.methods.get(slot as usize) {
            let name = m.name.strip_prefix("get ").unwrap_or(&m.name);
            let k = self.c.place(Place::Field(name.to_string()));
            self.c.escape(k);
        }
    }

    fn intrinsic(&mut self, e: &Expr, i: Intrinsic, args: &[Expr]) -> usize {
        use Intrinsic as I;
        match (i, args) {
            (I::ArrayPush, [xs, v]) if followed(self.cx, xs.ty) => {
                let k = self.group(xs);
                self.put(k, v);
                return k;
            }
            (I::Share | I::Clone, [x, rest @ ..]) if followed(self.cx, x.ty) => {
                rest.iter().for_each(|a| self.read(a));
                return self.group(x);
            }
            (I::ArrayWithCapacity | I::ArrayZeroed, _) => {
                args.iter().for_each(|a| self.escapes(a));
                return self.c.fresh();
            }
            // The object's keys that its type lacks go into the record (`{...x}` in JSX).
            (I::SpreadExtra, [r, x]) if followed(self.cx, r.ty) => {
                self.escapes(x);
                let k = self.group(r);
                self.put_hidden(k, x);
                return k;
            }
            _ if on_container(i) == OnContainer::Reads => {
                let mut first = None;
                for a in args {
                    if followed(self.cx, a.ty) {
                        let k = self.group(a);
                        first.get_or_insert(k);
                    } else {
                        self.escapes(a);
                    }
                }
                return first.unwrap_or_else(|| self.c.fresh());
            }
            // `o[k]`: any field.
            (I::KeyRead | I::KeyWrite, _) => self.c.by_key = true,
            // An object's fields copied as dynamic values (`{ ...o }` into a record).
            (I::SpreadObject, _) if !matches!(self.cx.ty.kind(e.ty), TyKind::Adt(d, _) if !super::std_type(self.cx, *d)) =>
            {
                self.c.by_key = true;
            }
            _ => {}
        }
        args.iter().for_each(|a| self.escapes(a));
        self.unknown()
    }

    /// What object `x` holds under keys its type lacks is put in the containers of group `k`: that is
    /// in the `any` it was converted from. An object the graph doesn't follow to its conversion, like
    /// one that crosses itself, says nothing of such keys: the run time reports a closure there that
    /// changes a variable its task still uses (std/lang/hooks/transfer.velt).
    fn put_hidden(&mut self, k: usize, x: &Expr) {
        let (Some((d, _)), ExprKind::Local(l, _)) = (self.of, &x.kind) else {
            return;
        };
        if let Some(&n) = self.g.ids.get(&Node::Local(d, *l)) {
            let from = self.g.converted_from(n);
            self.c.put.extend(from.into_iter().map(|n| (k, n)));
        }
    }

    /// The group whose container the call of `f`, one of std's functions, gives an element of.
    pub fn std_element(&mut self, f: DefId, args: &[Expr]) -> Option<usize> {
        match std_does(self.cx, f)? {
            Does::Element => self.std_call(f, args),
            _ => None,
        }
    }

    /// The call of `f`, one of std's functions on containers: the group of the container it gives,
    /// or gives an element of.
    fn std_call(&mut self, f: DefId, args: &[Expr]) -> Option<usize> {
        let does = std_does(self.cx, f)?;
        let (xs, rest) = args.split_first()?;
        if !followed(self.cx, xs.ty) {
            return None;
        }
        let k = self.group(xs);
        // A callback gets the elements, which are containers of their own in a container of
        // containers, and may get the container. One that is a part of this one is in its group.
        for a in rest {
            if matches!(self.cx.ty.kind(a.ty), TyKind::FnPtr { .. }) {
                let params = closure_params(self.cx, a);
                let part = |c: DefId, l| is_part(self.g, c, l);
                if params.is_none_or(|p| {
                    p.iter().any(|&(l, t)| {
                        followed(self.cx, t) && !closure(a).is_some_and(|c| part(c, l))
                    })
                }) {
                    self.c.escape(k);
                }
            }
        }
        for (c, l, _) in given_parts(self.cx, f, args) {
            if is_part(self.g, c, l) {
                let p = self.c.place(Place::Local(c, l));
                self.c.join(k, p);
            }
        }
        for (c, l, _) in given_elements(self.cx, f, args) {
            match self.c.elems.get(&(c, l)) {
                Some(&old) => self.c.join(old, k),
                None => {
                    self.c.elems.insert((c, l), k);
                }
            }
        }
        for a in rest {
            match does {
                Does::Puts => self.put(k, a),
                _ => self.escapes(a),
            }
        }
        Some(match does {
            Does::Makes => self.unknown(),
            _ => k,
        })
    }

    /// The call `v`, of a dynamic type, puts what it gives in the containers of group `k`.
    pub fn put_call(&mut self, k: usize, v: &Expr, callee: &Callee, args: &[Expr]) {
        use Intrinsic as I;
        if let (Callee::Intrinsic(I::Share | I::Clone | I::AnyTo | I::AnyToExact), [x, ..]) =
            (callee, args)
        {
            if types::is_dynamic(self.cx, x.ty) {
                return self.put(k, x);
            }
        }
        self.call(v, callee, args);
        let node = match callee {
            Callee::Def(g, _) if !is_std(self.cx, *g) => self.g.ids.get(&Node::Ret(*g)).copied(),
            _ => None,
        };
        self.put_node(k, node);
    }
}

/// Is parameter `l` of closure `c` a part of the container its call is on (`Graph::parts`)?
pub(super) fn is_part(g: &Graph, c: DefId, l: LocalId) -> bool {
    (g.ids.get(&Node::Local(c, l))).is_some_and(|n| g.parts.contains(n))
}

fn closure(e: &Expr) -> Option<DefId> {
    match e.kind {
        ExprKind::Closure(c) => Some(c),
        _ => None,
    }
}

/// The declared parameters of the closure literal `e`.
fn closure_params(cx: &Ctx, e: &Expr) -> Option<Vec<(LocalId, TyId)>> {
    let ExprKind::Closure(c) = &e.kind else {
        return None;
    };
    let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
        return None;
    };
    let declared = f.params.iter().skip(f.captures.len());
    Some(declared.map(|p| (p.local, p.ty)).collect())
}

/// The parameters of closure literals among `args` that std's function `f` gives elements of the
/// container it is called on (`xs.forEach((x) => …)`), and nothing else.
pub(in crate::ownership::local_async) fn given_elements(
    cx: &Ctx,
    f: DefId,
    args: &[Expr],
) -> Vec<(DefId, LocalId, TyId)> {
    let mut out = element_params(cx, f, args);
    out.retain(|&(_, _, ty)| super::is_element(cx, ty));
    out
}

/// [`given_elements`] that are no dynamic values but hold some.
pub(in crate::ownership::local_async) fn given_parts(
    cx: &Ctx,
    f: DefId,
    args: &[Expr],
) -> Vec<(DefId, LocalId, TyId)> {
    let mut out = element_params(cx, f, args);
    out.retain(|&(_, _, ty)| !super::is_element(cx, ty) && types::dynamic_root(cx, ty));
    out
}

fn element_params(cx: &Ctx, f: DefId, args: &[Expr]) -> Vec<(DefId, LocalId, TyId)> {
    let [xs, rest @ ..] = args else {
        return vec![];
    };
    // Most calls are told apart by their arguments.
    let closure = |a: &&Expr| matches!(a.kind, ExprKind::Closure(_));
    let Some(a) = rest.first().filter(closure) else {
        return vec![];
    };
    if !followed(cx, xs.ty) {
        return vec![];
    }
    let count = match std_method(cx, f) {
        Some((
            "T[]",
            "forEach" | "filter" | "map" | "find" | "findLast" | "findIndex" | "findLastIndex"
            | "some" | "every",
        ))
        | Some(("Set", "forEach")) => 1,
        // The value and the key.
        Some(("Map", "forEach")) => 2,
        _ => return vec![],
    };
    let (ExprKind::Closure(c), Some(params)) = (&a.kind, closure_params(cx, a)) else {
        return vec![];
    };
    (params.into_iter().take(count))
        .map(|(l, ty)| (*c, l, ty))
        .collect()
}

/// Does the call of `f` give an element of the container it is called on?
pub(super) fn gives_element(cx: &Ctx, f: DefId, args: &[Expr]) -> bool {
    args.first().is_some_and(|xs| followed(cx, xs.ty)) && std_does(cx, f) == Some(Does::Element)
}

/// Has what the call of `f` gives the elements of the container it is called on?
pub(in crate::ownership::local_async) fn keeps_elements(cx: &Ctx, f: DefId, args: &[Expr]) -> bool {
    args.first().is_some_and(|xs| followed(cx, xs.ty)) && std_does(cx, f) == Some(Does::Reads)
}

fn is_std(cx: &Ctx, f: DefId) -> bool {
    cx.try_fn(f).is_none_or(|i| cx.scopes[i.module].is_std)
}

/// Is `f` std's `recordShapedNew(shape, slots)`, which only record literals call
/// (body/expr/record_shaped.rs)?
fn shaped_literal(cx: &Ctx, f: DefId) -> bool {
    cx.try_fn(f).is_some_and(|i| {
        cx.scopes[i.module].is_std && i.name.rsplit("::").next() == Some("recordShapedNew")
    })
}

/// The type and the name of std's method `f`.
fn std_method<'a>(cx: &'a Ctx<'_>, f: DefId) -> Option<(&'a str, &'a str)> {
    let info = cx.try_fn(f)?;
    if !cx.scopes[info.module].is_std {
        return None;
    }
    let name = info.name.rsplit("::").next()?;
    let (of, method) = name.split_once('.')?;
    let symbol = (method.find("Symbol(")).map(|i| method[i + 7..].trim_end_matches(')'));
    Some((of, symbol.unwrap_or(method)))
}

/// What std's function `f` does with the container it is called on, if it is one known here.
fn std_does(cx: &Ctx, f: DefId) -> Option<Does> {
    match std_method(cx, f)? {
        ("T[]", "unshift" | "splice" | "fill" | "with" | "toSpliced" | "concat")
        | ("Map", "set")
        | ("Set", "add")
        | ("Channel", "send" | "trySend")
        | ("Record", "recordSet" | "recordExtend" | "recordExtendMaybe") => Some(Does::Puts),
        ("T[]", "map") => Some(Does::Makes),
        ("T[]", "at" | "find" | "findLast" | "shift")
        | ("Map", "get" | "mapAt" | "mapValueAt" | "mapKeyAt" | "mapEntryAt")
        | ("Set", "mapKeyAt" | "mapEntryAt")
        | ("Record", "recordGet" | "recordAt") => Some(Does::Element),
        (
            "T[]",
            "forEach" | "filter" | "findIndex" | "findLastIndex" | "some" | "every" | "indexOf"
            | "lastIndexOf" | "includes" | "slice" | "swap" | "reverse" | "copyWithin" | "truncate"
            | "length" | "get length" | "set length" | "toReversed" | "isEmpty" | "entries"
            | "join" | "toString",
        )
        | (
            "Map",
            "size" | "has" | "delete" | "clear" | "keys" | "values" | "entries" | "forEach"
            | "mapCursor" | "mapAdvance" | "mapLiveAt",
        )
        | (
            "Set",
            "size" | "has" | "delete" | "clear" | "isEmpty" | "keys" | "values" | "entries"
            | "forEach" | "mapCursor" | "mapAdvance",
        )
        | (
            "Record",
            "recordDelete" | "recordHas" | "recordInAny" | "recordSize" | "recordKeyNames"
            | "recordValues" | "recordEntries",
        )
        | ("Channel", "receive" | "tryReceive" | "close")
        | ("Object", "keys" | "values" | "entries") => Some(Does::Reads),
        _ => None,
    }
}
