//! Calls, in the walk that groups containers ([`super::flow`]).

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Callee, Def, DefId, Expr, Intrinsic, LocalId, TyId, TyKind};
use crate::ownership::local_async::graph::Node;
use crate::ownership::local_async::types;

use super::flow::Flow;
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
            (
                I::ArrayLen
                | I::SpreadLen
                | I::ArrayPop
                | I::ArrayRemove
                | I::ArrayTruncate
                | I::ArraySwap
                | I::ArrayReserve
                | I::Print
                | I::PrintErr
                | I::IsNull
                | I::IsNullish
                | I::Truthy
                | I::LooseEq
                | I::Same,
                _,
            ) => {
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
        // containers.
        let callback = rest
            .iter()
            .any(|a| matches!(self.cx.ty.kind(a.ty), TyKind::FnPtr { .. }));
        if callback && holds_containers(self.cx, xs.ty) {
            self.c.escape(k);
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
        if let (Callee::Intrinsic(Intrinsic::Share | Intrinsic::Clone), [x]) = (callee, args) {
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

/// Does a container of type `t` hold containers?
fn holds_containers(cx: &Ctx, t: TyId) -> bool {
    let t = match cx.ty.kind(t) {
        TyKind::Option(x, _) => *x,
        _ => t,
    };
    (crate::types::contents(cx.ty.kind(t)).into_iter()).any(|p| followed(cx, p))
}

fn is_std(cx: &Ctx, f: DefId) -> bool {
    cx.try_fn(f).is_none_or(|i| cx.scopes[i.module].is_std)
}

/// What std's function `f` does with the container it is called on, if it is one known here.
fn std_does(cx: &Ctx, f: DefId) -> Option<Does> {
    let info = cx.try_fn(f)?;
    if !cx.scopes[info.module].is_std {
        return None;
    }
    let name = info.name.rsplit("::").next()?;
    let (of, method) = name.split_once('.')?;
    let symbol = (method.find("Symbol(")).map(|i| method[i + 7..].trim_end_matches(')'));
    match (of, symbol.unwrap_or(method)) {
        ("T[]", "unshift" | "splice" | "fill" | "with" | "toSpliced" | "concat")
        | ("Map", "set")
        | ("Set", "add")
        | ("Channel", "send" | "trySend")
        | ("Record", "recordSet" | "recordExtend" | "recordExtendMaybe") => Some(Does::Puts),
        ("T[]", "map") => Some(Does::Makes),
        ("T[]", "at" | "find" | "findLast" | "shift")
        | ("Map", "get" | "mapAt" | "mapValueAt" | "mapKeyAt" | "mapEntryAt")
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
            | "forEach",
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
