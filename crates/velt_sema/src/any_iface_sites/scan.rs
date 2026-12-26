//! What one body holds of what this module's questions are about ([`Scan`]). A round asks more than
//! ten of them, each of every body of the program, so what a body holds is kept with it until it is
//! written (`DefTable::kept`, #7066).

use velt_common::std_hooks::{hook_index as ix, HOOKS};
use velt_common::Span;

use super::KeySources;
use crate::ctx::{Ctx, DefTable, Item};
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, StmtKind as S, TyId, TyKind};
use crate::types::Types;
use crate::visit_ref as visit;

/// A definition instantiated: with which type arguments, where.
pub(super) type Site = (DefId, Vec<TyId>, Span);

/// A generic interface method called through an interface value or a bound: the interface, the
/// slot, the interface arguments, the method's own type arguments, where.
type IfaceCall = (DefId, u32, (Vec<TyId>, Vec<TyId>), Span);

/// What the code of a unit holds: its conversions (target type, where), the definitions it
/// instantiates, and its calls of generic interface methods through a bound (the receiver's
/// type, the interface, the slot, where).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Scan {
    pub(super) convs: Vec<(TyId, Span)>,
    /// The conversions of a typed value through `any` (`v as X`, `a as A & B`): the value's
    /// type, the target and where the value is ([`super::instantiated_casts`]).
    pub(super) casts: Vec<(TyId, TyId, Span)>,
    /// The types of the values converted to `any`: a function in one (also in its fields,
    /// elements and options) converts the arguments of a call through `any` to its parameter
    /// types ([`super::instantiated_conversions`]).
    pub(super) held: Vec<TyId>,
    /// The definitions its code names with type arguments, and its closures. `true`: an instance
    /// of a generic class or struct is made (`new C<A>`, a literal), which runs its constructor.
    pub(super) sites: Vec<(bool, Site)>,
    pub(super) bounds: Vec<(TyId, DefId, u32, Span)>,
    /// The types of the values `Object.defineProperty` of a dynamic value is given (std's
    /// `addedDefine`, `body::expr::added_props`) before their conversion to `any`, with the
    /// type of the descriptor's `value` and where ([`super::added_define_values`]).
    pub(super) defines: Vec<(TyId, Option<TyId>, Span)>,
    /// The keys written through `any` (`Intrinsic::AnySet`), `None` for one computed at run time
    /// ([`super::conversions_and_keys`]).
    pub(super) written: Vec<Option<String>>,
    /// A generic interface method called through an interface value or a bound may run the
    /// method of each class implementing it.
    pub(super) iface_calls: Vec<IfaceCall>,
    /// The receivers and slots of the calls through class vtables.
    pub(super) virtuals: Vec<(TyId, u32)>,
}

/// What of the program outside a body decides what its [`Scan`] holds: std's dynamic types and
/// `addedDefine`, once they are loaded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Key {
    /// A conversion to an interface (`const s: Src = new S()`) is not one to `any`: what is
    /// held is only what reaches `any`, `unknown`, `object` or `Function`.
    dynamic: Option<((DefId, DefId), (DefId, DefId))>,
    /// std's `addedDefine`, which `Object.defineProperty` of a dynamic value calls on the value
    /// held in the block's first temporary (`body::expr::added_props`).
    added_define: Option<DefId>,
}

pub(super) struct Scanner {
    pub(super) key: Key,
}

impl Scanner {
    pub(super) fn of(cx: &Ctx) -> Scanner {
        let added_define = match cx.std_def(&HOOKS[ix::added_define].qualified()) {
            Some(Item::Def(d)) => Some(d),
            _ => None,
        };
        let dynamic = cx.any.map(|a| ((a.any, a.unknown), (a.object, a.function)));
        Scanner {
            key: Key {
                dynamic,
                added_define,
            },
        }
    }

    /// What the body of a function, or the initializer of a module constant, holds.
    pub(super) fn def(&self, tys: &Types, d: &Def) -> Option<Scan> {
        crate::check_work::add_body_scan();
        let mut u = Scan::default();
        match d {
            Def::Fn(f) => visit::exprs(&f.body.block, &mut |e| self.expr(tys, &mut u, e)),
            Def::Global(g) => visit::exprs_in(&g.init, &mut |e| self.expr(tys, &mut u, e)),
            _ => return None,
        }
        Some(u)
    }

    /// What the initializers `inits` hold.
    pub(super) fn exprs<'e>(&self, tys: &Types, inits: impl Iterator<Item = &'e Expr>) -> Scan {
        let mut u = Scan::default();
        for e in inits {
            visit::exprs_in(e, &mut |e| self.expr(tys, &mut u, e));
        }
        u
    }

    fn to_dynamic(&self, t: &TyKind) -> bool {
        match (t, self.key.dynamic) {
            (TyKind::Dyn(d, _), Some(((a, b), (c, e)))) => [a, b, c, e].contains(d),
            _ => false,
        }
    }

    fn expr(&self, tys: &Types, u: &mut Scan, e: &Expr) {
        match &e.kind {
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnySet),
                ..
            } => KeySources::note_write(&mut u.written, e),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyTo),
                args,
            } => {
                // A `null` alone (`x!` of a `T | null`, for a `T` that holds one) is converted to no
                // interface and no function (#6916).
                let null =
                    |a: &Expr| matches!(unwrap_to_dyn(a).kind, E::Lit(crate::hir::Lit::Null));
                if !args.first().is_some_and(null) {
                    u.convs.push((e.ty, e.span));
                }
                // Its value is in `held` too (the arm below).
                if let [a @ Expr {
                    kind: E::ToDyn { expr, .. },
                    ..
                }] = args.as_slice()
                {
                    if self.to_dynamic(tys.kind(a.ty)) {
                        u.casts.push((expr.ty, e.ty, a.span));
                    }
                }
            }
            E::ToDyn { expr, .. }
                if self.to_dynamic(tys.kind(e.ty)) && !super::held_params::installed(expr) =>
            {
                u.held.push(expr.ty)
            }
            E::Call {
                callee:
                    Callee::Dyn {
                        slot,
                        method_type_args,
                    },
                args,
            } => {
                if let Some(TyKind::Dyn(i, iargs)) = args.first().map(|a| tys.kind(a.ty)) {
                    let targs = (iargs.clone(), method_type_args.clone());
                    let call = (*i, *slot, targs, e.span);
                    u.iface_calls.push(call);
                }
            }
            E::Call {
                callee:
                    Callee::ParamMethod {
                        iface,
                        iface_args,
                        slot,
                        method_type_args,
                    },
                args,
            } => {
                let call = (
                    *iface,
                    *slot,
                    (iface_args.clone(), method_type_args.clone()),
                    e.span,
                );
                u.iface_calls.push(call);
                if let Some(recv) = args.first() {
                    u.bounds.push((recv.ty, *iface, *slot, e.span));
                }
            }
            E::Call {
                callee: Callee::Virtual { slot },
                args,
            } => {
                if let Some(recv) = args.first() {
                    u.virtuals.push((recv.ty, *slot));
                }
            }
            E::Closure(c) => u.sites.push((false, (*c, vec![], e.span))),
            E::Block(b) if self.key.added_define.is_some() => {
                // The call, or the status it answers bound to a temporary (a refusal throws).
                let call = b.stmts.iter().find_map(|s| match &s.kind {
                    S::Expr(c) | S::Let { init: Some(c), .. } => match &c.kind {
                        E::Call {
                            callee: Callee::Def(f, _),
                            args,
                        } if Some(*f) == self.key.added_define => Some(args),
                        _ => None,
                    },
                    _ => None,
                });
                if let (Some(args), Some(S::Let { init: Some(x), .. })) =
                    (call, b.stmts.first().map(|s| &s.kind))
                {
                    let value = args.get(2).map(|v| unwrap_to_dyn(v).ty);
                    u.defines.push((unwrap_to_dyn(x).ty, value, e.span));
                }
            }
            E::New {
                def: g,
                type_args: targs,
                ..
            }
            | E::AdtLit {
                def: g,
                type_args: targs,
                ..
            } if !targs.is_empty() => {
                u.sites.push((true, (*g, targs.clone(), e.span)));
            }
            E::Call {
                callee: Callee::Def(g, targs),
                ..
            }
            | E::FnRef(g, targs)
                if !targs.is_empty() =>
            {
                u.sites.push((false, (*g, targs.clone(), e.span)))
            }
            _ => {}
        }
    }
}

/// As std's stage ends: the scan of each of its definitions (`Ctx::std_scans`), and what they depend
/// on (`units::Summaries::scans_key`).
pub(crate) fn of_unit(cx: &Ctx) -> (DefTable<Option<Scan>>, Key) {
    let scanner = Scanner::of(cx);
    let scans = (0..cx.defs.len())
        .map(|i| scanner.def(&cx.ty, cx.defs[i].as_ref()?))
        .collect::<Vec<_>>();
    (scans.into(), scanner.key)
}

/// Does the unit keep the scan of definition `i`? One whose code is the program's to check again is
/// read.
pub(super) fn is_kept(cx: &Ctx, key: &Key, i: usize) -> bool {
    i < cx.std_scans.len() && cx.defs.is_frozen(i) && cx.unit_sums.scans_key == *key
}

/// The scan the unit keeps of definition `i`; compared with its code's with
/// `VELT_UNITS_KEPT_CHECK=1`.
pub(super) fn kept(cx: &Ctx, scanner: &Scanner, i: usize) -> Option<Scan> {
    let kept = cx.std_scans[i].clone();
    if crate::body::lazy_std::kept_check() {
        let read = cx.defs[i].as_ref().and_then(|d| scanner.def(&cx.ty, d));
        assert!(
            read == kept,
            "ICE: the scan kept of std's definition {i} is not its code's:\n{kept:?}\n{read:?}"
        );
    }
    kept
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    Scan { convs, casts, held, sites, bounds, defines, written, iface_calls, virtuals, }
    Key { dynamic, added_define, }
}

/// `e` out of its conversions to dynamic types.
fn unwrap_to_dyn(mut e: &Expr) -> &Expr {
    while let E::ToDyn { expr, .. } = &e.kind {
        e = expr;
    }
    e
}
