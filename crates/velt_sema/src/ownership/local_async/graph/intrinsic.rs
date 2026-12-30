//! Intrinsic calls in the graph: the boundaries (`spawn`, `shared(...)`, a channel, a settled
//! promise, an install on the workers) and what goes into `any`.

use crate::hir::{Expr, ExprKind as E, Intrinsic};

use super::{dynamic, untyped, Boundary, Node, Settle, To, Walk, Why, CROSSES, STORE};

impl Walk<'_, '_> {
    pub(super) fn intrinsic(&mut self, e: &Expr, i: Intrinsic, args: &[Expr], to: To) {
        // A generic function value going into `any` (or copied by a spread) may be called where
        // the walk doesn't see it (`super::generic_closures`).
        if matches!(
            i,
            Intrinsic::ToAny | Intrinsic::SpreadObject | Intrinsic::SpreadParam
        ) {
            for a in args {
                let dynamic = matches!(i, Intrinsic::ToAny | Intrinsic::SpreadParam);
                self.g.dyn_calls.escape(self.cx, a.ty, dynamic);
            }
        }
        // What only inspects a borrowed `any` (`typeof x`, `x === y`, `Array.isArray(x)`) keeps
        // nothing: a value converted to `any` for it is read here, not made a dynamic value.
        if dynamic::inspects_only(i) {
            for a in args {
                match &a.kind {
                    E::ToDyn { expr: x, .. } => self.value(x, To::Drop),
                    _ => self.value(a, To::Drop),
                }
            }
            return self.unknown(e, to);
        }
        self.g.spreads_extra |= matches!(i, Intrinsic::SpreadExtra);
        if matches!(i, Intrinsic::KeyWrite) {
            self.key_write(args);
        }
        if matches!(i, Intrinsic::AnySet) {
            return self.any_store(e, args, to);
        }
        if let (Intrinsic::RecordViewSet, [_, _, v]) = (i, args) {
            let n = self.g.node(Node::Conv(self.g.nodes.len() as u32), v.ty);
            self.value(v, To::Node(n, None));
            self.g.view_stores.push(n);
        }
        if let Some(fixed) = untyped::fixed_args(i) {
            return self.untyped_call(e, i, args, fixed, to);
        }
        if let (Intrinsic::AnyTo | Intrinsic::AnyToExact, [x, ..]) = (i, args) {
            if !self.std {
                self.g.from_any.insert(e.ty);
            }
            return self.converted(e, x, to);
        }
        // A share of the value as an `any` (kept, as other intrinsics' arguments are).
        // A spread of a generic value into `unknown` arguments shares its elements as `any`s
        // (`body::expr::spread_param`).
        if let (Intrinsic::ToAny | Intrinsic::SpreadParam, [x]) = (i, args) {
            self.made_dynamic(x, e.span, Some(e.ty), STORE);
            return self.unknown(e, to);
        }
        let boundary = match i {
            Intrinsic::Share | Intrinsic::Clone => {
                if let Some((x, rest)) = args.split_first() {
                    self.value(x, to);
                    rest.iter().for_each(|a| self.value(a, To::Drop));
                }
                return;
            }
            Intrinsic::Spawn | Intrinsic::SpawnHandled => {
                let why = self.why(e.span, Boundary::Spawn);
                // The promise; `spawn(p, { worker })`'s worker index is a plain value.
                if let Some((p, rest)) = args.split_first() {
                    if !self.std && matches!(p.kind, E::Closure(_)) {
                        self.g.spawn_parents.push(self.d);
                    }
                    self.spawned(p, why);
                    rest.iter().for_each(|a| self.value(a, To::Drop));
                }
                return self.unknown(e, to);
            }
            // std's raw slot on this task: a value stored as it is stays on the task that stores
            // it (one for another task goes through `slotTransfer` first, the boundary), so it
            // is held here, not kept in the heap where crossing values could reach it.
            Intrinsic::SlotStore | Intrinsic::SlotForget => {
                args.iter().for_each(|a| self.value(a, To::Drop));
                return self.unknown(e, to);
            }
            Intrinsic::SharedNew => Some(Boundary::Shared),
            Intrinsic::MutexNew | Intrinsic::RwLockNew => Some(Boundary::Mutex),
            Intrinsic::SlotPut | Intrinsic::SlotTransfer => Some(Boundary::Channel),
            Intrinsic::Transfer => Some(Boundary::Settle),
            Intrinsic::WorkerInstall => Some(Boundary::Install),
            _ => None,
        };
        // std transfers a settling value only off the promise's home task (`resolve` called on
        // another): the value goes to a node of its own, which crosses once the function holding
        // the `transfer` may run off its task (`super::settles`, #379).
        if let (Some(Boundary::Settle), Some(why)) = (boundary, self.why(e.span, Boundary::Settle))
        {
            // std rejects a promise in one function (std/lang/promise/settle.velt).
            let of = self.cx.try_fn(self.d);
            let rejects = of.is_some_and(|f| f.name.ends_with("::rejectFrom"));
            for a in args {
                let k = self.g.settles.len() as u32;
                let node = self.g.node(Node::Settle(k), a.ty);
                self.value(a, To::Node(node, None));
                self.g.settles.push(Settle {
                    node,
                    owner: self.d,
                    why,
                    rejects,
                });
            }
            return self.unknown(e, to);
        }
        let sink = match boundary {
            Some(b) => To::Flag(CROSSES, self.why(e.span, b)),
            None => STORE,
        };
        for a in args {
            // A value that can't carry a function (a `string` std moves into raw memory) takes
            // no closure across, whatever the graph joined to it (#379).
            if boundary.is_some() && !super::super::types::carries_fn(self.cx, a.ty) {
                self.value(a, To::Drop);
                continue;
            }
            let in_value = boundary == Some(Boundary::Shared)
                && !matches!(self.cx.ty.kind(a.ty), crate::hir::TyKind::FnPtr { .. });
            let sink = match sink {
                To::Flag(f, Some(w)) => To::Flag(f, Some(Why { in_value, ..w })),
                other => other,
            };
            self.value(a, sink);
        }
        self.unknown(e, to);
    }
}
