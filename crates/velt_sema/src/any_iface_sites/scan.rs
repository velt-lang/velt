//! What [`super::collect`] finds in one definition's code ([`Code`]), by [`Code::expr`] alone: the
//! code of std's unit was scanned when the unit was made, which keeps the result
//! (`Ctx::std_code`), so a check by units decodes no body of std's for it. With
//! `VELT_UNITS_KEPT_CHECK=1` the body is scanned too and compared.

use velt_common::std_hooks::{hook_index as ix, HOOKS};
use velt_common::Span;

use super::key_sources::KeySources;
use super::{unwrap_to_dyn, Unit};
use crate::ctx::{Ctx, Item};
use crate::defs::DefInfo;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, StmtKind as S, TyId, TyKind};
use crate::types::Types;
use crate::visit_ref as visit;

/// A generic interface method called through an interface value or a bound.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct IfaceCall {
    pub(super) iface: DefId,
    pub(super) slot: u32,
    pub(super) iface_args: Vec<TyId>,
    /// The method's own type arguments.
    pub(super) margs: Vec<TyId>,
    pub(super) span: Span,
}

/// What a definition's code holds, before what depends on the program's classes is added.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Code {
    /// Its `sites` are those the code names: without the constructor of an object made, and the
    /// methods an interface call or an instance made may run.
    pub(super) unit: Unit,
    /// Which of the sites make an instance of a generic class or struct (`new C<A>`, a literal).
    pub(super) made: Vec<usize>,
    pub(super) iface_calls: Vec<IfaceCall>,
    /// The receivers and slots of the calls through class vtables.
    pub(super) virtuals: Vec<(TyId, u32)>,
}

/// What the scan asks of the check.
pub(super) struct Scan<'a> {
    tys: &'a Types,
    /// A conversion to an interface (`const s: Src = new S()`) is not one to `any`: what is held
    /// is only what reaches `any`, `unknown`, `object` or `Function`.
    dynamic: Option<[DefId; 4]>,
    /// std's `addedDefine`, which `Object.defineProperty` of a dynamic value calls on the value
    /// held in the block's first temporary (`body::expr::added_props`).
    added_define: Option<DefId>,
}

impl<'a> Scan<'a> {
    pub(super) fn of(cx: &'a Ctx) -> Self {
        let added_define = match cx.std_def(&HOOKS[ix::added_define].qualified()) {
            Some(Item::Def(d)) => Some(d),
            _ => None,
        };
        Scan {
            tys: &cx.ty,
            dynamic: cx
                .any
                .as_ref()
                .map(|a| [a.any, a.unknown, a.object, a.function]),
            added_define,
        }
    }

    fn to_dynamic(&self, t: &TyKind) -> bool {
        match (t, self.dynamic) {
            (TyKind::Dyn(d, _), Some(ds)) => ds.contains(d),
            _ => false,
        }
    }

    /// The code of function or module constant (or static field) `i`; `None` for any other
    /// definition.
    pub(super) fn code(&self, cx: &Ctx, i: usize) -> Option<Code> {
        let kept = cx.kept_code(DefId(i as u32));
        if let (Some(kept), false) = (kept, crate::body::lazy_std::kept_check()) {
            return kept.conversions.clone();
        }
        let mut c = Code::default();
        let mut each = |e: &Expr| c.expr(self, e);
        let found = match (cx.defs.get(i).and_then(|d| d.as_ref()), cx.info.get(i)) {
            (Some(Def::Fn(f)), _) => {
                visit::exprs(&f.body.block, &mut each);
                true
            }
            (Some(Def::Global(g)), _) => {
                visit::exprs_in(&g.init, &mut each);
                true
            }
            // Its initializer is not moved to `defs` yet.
            (_, Some(DefInfo::Global(g))) => match &g.init {
                Some(init) => {
                    visit::exprs_in(init, &mut each);
                    true
                }
                None => false,
            },
            _ => false,
        };
        let found = found.then_some(c);
        if let Some(kept) = kept {
            assert_eq!(
                kept.conversions, found,
                "ICE: the conversions kept of std's definition {i} are not its code's"
            );
        }
        found
    }
}

impl Code {
    /// Adds what expression `e` is.
    pub(super) fn expr(&mut self, scan: &Scan, e: &Expr) {
        let u = &mut self.unit;
        match &e.kind {
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnySet),
                ..
            } => KeySources::note_write(&mut u.written, e),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyTo),
                args,
            } => {
                u.convs.push((e.ty, e.span));
                // Its value is in `held` too (the arm below).
                if let [a @ Expr {
                    kind: E::ToDyn { expr, .. },
                    ..
                }] = args.as_slice()
                {
                    if scan.to_dynamic(scan.tys.kind(a.ty)) {
                        u.casts.push((expr.ty, e.ty, a.span));
                    }
                }
            }
            E::ToDyn { expr, .. } if scan.to_dynamic(scan.tys.kind(e.ty)) => u.held.push(expr.ty),
            E::Call {
                callee:
                    Callee::Dyn {
                        slot,
                        method_type_args,
                    },
                args,
            } => {
                if let Some(TyKind::Dyn(i, iargs)) = args.first().map(|a| scan.tys.kind(a.ty)) {
                    let call = IfaceCall {
                        iface: *i,
                        slot: *slot,
                        iface_args: iargs.clone(),
                        margs: method_type_args.clone(),
                        span: e.span,
                    };
                    self.iface_calls.push(call);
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
                let call = IfaceCall {
                    iface: *iface,
                    slot: *slot,
                    iface_args: iface_args.clone(),
                    margs: method_type_args.clone(),
                    span: e.span,
                };
                self.iface_calls.push(call);
                if let Some(recv) = args.first() {
                    u.bounds.push((recv.ty, *iface, *slot, e.span));
                }
            }
            E::Call {
                callee: Callee::Virtual { slot },
                args,
            } => {
                if let Some(recv) = args.first() {
                    self.virtuals.push((recv.ty, *slot));
                }
            }
            E::Closure(c) => u.sites.push((*c, vec![], e.span)),
            E::Block(b) if scan.added_define.is_some() => {
                // The call, or the status it answers bound to a temporary (a refusal throws).
                let call = b.stmts.iter().find_map(|s| match &s.kind {
                    S::Expr(c) | S::Let { init: Some(c), .. } => match &c.kind {
                        E::Call {
                            callee: Callee::Def(f, _),
                            args,
                        } if Some(*f) == scan.added_define => Some(args),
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
                self.made.push(u.sites.len());
                u.sites.push((*g, targs.clone(), e.span));
            }
            E::Call {
                callee: Callee::Def(g, targs),
                ..
            }
            | E::FnRef(g, targs)
                if !targs.is_empty() =>
            {
                u.sites.push((*g, targs.clone(), e.span))
            }
            _ => {}
        }
    }
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::sparse::sparse! {
    Unit { convs, casts, held, sites, bounds, defines, written, }
    Code { unit, made, iface_calls, virtuals, }
}
crate::units::codec::structs! {
    IfaceCall { iface, slot, iface_args, margs, span, }
}
