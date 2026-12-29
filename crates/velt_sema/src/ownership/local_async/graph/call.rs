//! Calls in the flow graph: a direct call passes its arguments into the callee's parameters and
//! takes its result; a call through a function value records an `Indirect` call, whose callee
//! and arguments get nodes of their own (`super::super::call_sites`); a dispatched call records
//! the methods it may reach.

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Lit, LocalId, TyId, TyKind};

use super::super::call_sites::Indirect;
use super::{Node, To, Walk, STORE, STORED};

impl Walk<'_, '_> {
    /// Is `f` a read of a variable holding an accessor that `Object.defineProperty` replaces
    /// (`crate::defined_accessors::is_accessor_cell`)?
    pub(super) fn accessor_cell(&self, mut f: &Expr) -> bool {
        loop {
            match &f.kind {
                E::UnwrapSome(x, _) | E::Cast(x) | E::UnwrapVariant { expr: x, .. } => f = x,
                // A constant's own local (`Self::local`) is no variable of the program's.
                E::Local(..) if !self.g.consts.is_empty() => return false,
                E::Local(l, _) => {
                    let name = &self.f.body.locals[l.0 as usize].name;
                    return crate::defined_accessors::is_accessor_cell(name);
                }
                _ => return false,
            }
        }
    }

    pub(super) fn call(&mut self, e: &Expr, callee: &Callee, args: &[Expr], to: To) {
        match callee {
            Callee::Def(g, targs) => {
                self.g.callers.entry(*g).or_default().push(self.d);
                if !targs.is_empty() {
                    let site = (self.d, targs.clone());
                    self.g.insts.entry(*g).or_default().push(site);
                }
                self.callbacks(*g, args);
                self.put_in_record(*g, args);
                if let (true, [x]) = (gives_argument(self.cx, *g), args) {
                    return self.value(x, to);
                }
                let direct = matches!(&self.cx.defs[g.0 as usize], Some(Def::Fn(gf)) if gf.params.len() >= args.len());
                self.pass_to_params(Some(*g), args, e.span);
                *self.g.held.direct.entry(*g).or_insert(true) &= direct;
                if direct {
                    let n = self.ret_node(*g);
                    self.connect(n, to);
                    self.std_result(e, (*g, targs), args, to);
                } else {
                    self.unknown(e, to);
                }
            }
            Callee::Indirect(f) => {
                let call = self.g.indirect.len() as u32;
                // Where the called value comes from, so that a closure that stays in locals is
                // matched only with the calls it may reach (`super::call_sites`).
                let callee = self.g.node(Node::Callee(call), f.ty);
                self.value(f, To::Node(callee, None));
                // A variable of `Object.defineProperty`'s rewrite holds only closures of this
                // function, which keep nothing as a function value might.
                let cell = self.accessor_cell(f);
                let mut nodes = vec![];
                for (i, a) in args.iter().enumerate() {
                    let n = self.g.node(Node::Arg(call, i as u32), a.ty);
                    self.value(a, To::Node(n, None));
                    // The callee runs on this task; what it keeps, it keeps in the heap.
                    if !cell {
                        self.g.seeds.push((n, STORED, None));
                    }
                    nodes.push(n);
                }
                self.g.indirect.push(Indirect {
                    ty: f.ty,
                    callee,
                    args: nodes,
                    span: e.span,
                    home: self.home,
                    owner: self.d,
                    only: cell.then_some(self.d),
                });
                if let To::Node(m, _) = to {
                    let callees = self.g.call_results.entry(m).or_default();
                    if !callees.contains(&callee) {
                        callees.push(callee);
                    }
                }
                self.unknown(e, to);
            }
            Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
                // What the callee keeps, it keeps in the heap; a parameter of a method it may
                // reach that crosses makes the argument cross (`super::crossing_params`).
                let call = self.g.dispatched_calls.len() as u32;
                let mut nodes = vec![];
                for (i, a) in args.iter().enumerate() {
                    if i == 0 {
                        self.value(a, To::Drop);
                        nodes.push(None);
                        continue;
                    }
                    let n = self.g.node(Node::DArg(call, i as u32), a.ty);
                    self.value(a, To::Node(n, None));
                    self.g.seeds.push((n, STORED, None));
                    nodes.push(Some(n));
                }
                if let (
                    Callee::Dyn {
                        slot,
                        method_type_args,
                    },
                    Some(r),
                ) = (callee, args.first())
                {
                    (self.g.dyn_calls).call(self.cx, self.d, r.ty, *slot, method_type_args);
                }
                if let Callee::ParamMethod {
                    iface,
                    slot,
                    method_type_args,
                    ..
                } = callee
                {
                    (self.g.dyn_calls).bounded(*iface, self.d, *slot, method_type_args);
                }
                let targets =
                    super::super::unknown_callees::dispatch_targets(self.cx, callee, args);
                self.g
                    .dispatched_calls
                    .push((targets, nodes, e.span, self.home));
                self.unknown(e, to);
            }
            Callee::Intrinsic(i) => self.intrinsic(e, *i, args, to),
        }
    }

    /// Notes a function the program puts in a record (`r[k] = f`, `{ [k]: f }`), with its name where it is
    /// known: a record may be a view of an object (`FnFields::in_records`).
    fn put_in_record(&mut self, g: DefId, args: &[Expr]) {
        let name = match &self.cx.defs[g.0 as usize] {
            Some(Def::Fn(f)) if !self.std => crate::record_traps::record_method(&f.name),
            _ => None,
        };
        let is_put = name.is_some_and(|n| {
            let n = n.trim_start_matches("\u{FFFF}Symbol(");
            n.starts_with("recordSet") || n.starts_with("recordExtend")
        });
        let (true, [_, rest @ .., v]) = (is_put, args) else {
            return;
        };
        if !self.may_be_fn(v.ty) {
            return;
        }
        let name = rest.first().and_then(|k| match &k.kind {
            E::Lit(Lit::Str(s)) => Some(s.to_string()),
            _ => None,
        });
        let n = self.g.node(Node::Conv(self.g.nodes.len() as u32), v.ty);
        self.value(v, To::Node(n, None));
        self.g.fn_fields.in_records.push((name, n));
    }

    /// May what a record is given as `t`, a value or another record's values, be a function itself? Not an
    /// object or a list with one in it, which is found by its own type.
    fn may_be_fn(&self, t: TyId) -> bool {
        let t = crate::body::lazy_std::record_args(self.cx, t).map_or(t, |(_, value)| value);
        let itself = match self.cx.ty.kind(t) {
            TyKind::Option(x, _) => *x,
            _ => t,
        };
        let object = match self.cx.ty.kind(itself) {
            TyKind::Adt(d, _) => self.cx.adt(*d).is_some(),
            TyKind::Array(_) | TyKind::Map(..) | TyKind::Tuple(_) => true,
            _ => false,
        };
        !object && super::super::types::carries_fn(self.cx, t)
    }

    /// The arguments of a direct call of `callee` (a function, or a constructor whose first
    /// parameter is `this`) flow into its parameters; anything else they are passed to is
    /// treated as storing them.
    pub(super) fn pass_to_params(&mut self, callee: Option<DefId>, args: &[Expr], span: Span) {
        let params: Option<Vec<LocalId>> = callee.and_then(|g| match &self.cx.defs[g.0 as usize] {
            Some(Def::Fn(gf)) if gf.params.len() >= args.len() => {
                let skip = gf.params.len() - args.len();
                Some(gf.params[skip..].iter().map(|p| p.local).collect())
            }
            _ => None,
        });
        let (Some(g), Some(params)) = (callee, params) else {
            for a in args {
                self.value(a, STORE);
            }
            return;
        };
        let Some(Def::Fn(gf)) = &self.cx.defs[g.0 as usize] else {
            return;
        };
        for (a, l) in args.iter().zip(params) {
            let ty = gf.body.locals[l.0 as usize].ty;
            let n = self.g.node(Node::Local(g, l), ty);
            self.value(a, To::Node(n, Some((span, self.home))));
        }
    }
}

/// Does function `g` give back its argument, or what that holds? `proxyTargetOf` of std's hooks,
/// which the compiler calls wherever it asks for the class of a value in a program with a `Proxy`:
/// followed like any function, a value given to one of its calls would come out of all of them.
/// By its name: that a path which entered std by a call's result leaves it at no other call
/// (`Why::step`) isn't enough, as an `any` that crosses takes with it all that was made one.
fn gives_argument(cx: &Ctx, g: DefId) -> bool {
    matches!(&cx.defs[g.0 as usize], Some(Def::Fn(f)) if f.name == "std/lang/hooks/proxy_walk::proxyTargetOf")
}
