//! The parts of a function body that say where a value gets (`super::confined`).

use crate::hir::{
    Callee, DefId, Expr, ExprKind as E, FnDef, Intrinsic as I, LocalId, Pat, PatKind, Stmt,
    StmtKind as S, TyId,
};
use crate::ownership::local_closures::walk::{self, Visit};

/// The parts of a body the flow is found in.
#[derive(Default)]
pub(super) struct Parts {
    /// The variables made from a value: `let`, a pattern, an assignment.
    pub(super) binds: Vec<(Vec<LocalId>, Expr)>,
    pub(super) assigns: Vec<(Expr, Expr)>,
    pub(super) calls: Vec<Expr>,
    pub(super) closures: Vec<DefId>,
    pub(super) leaves: Vec<Expr>,
    pub(super) thrown: Vec<Expr>,
    pub(super) caught: Vec<LocalId>,
}

impl Visit for Parts {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Let {
                local,
                init: Some(e),
            } => self.binds.push((vec![*local], e.clone())),
            S::LetPat { pat, init } => self.binds.push((bound(pat), (**init).clone())),
            S::ForOf { binding, iter, .. } => self.binds.push((bound(binding), (**iter).clone())),
            S::Return(Some(e)) => self.leaves.push(e.clone()),
            S::Try {
                catch: Some((Some(l), _)),
                ..
            } => self.caught.push(*l),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Match { scrutinee, arms } => {
                let locals = arms.iter().flat_map(|a| bound(&a.pat)).collect();
                self.binds.push((locals, (**scrutinee).clone()));
            }
            E::Assign { place, value } | E::CompoundAssign { place, value, .. } => {
                self.assigns.push(((**place).clone(), (**value).clone()))
            }
            E::Call {
                callee: Callee::Intrinsic(I::Yield),
                args,
            } => self.leaves.extend(args.iter().cloned()),
            E::Call { .. } | E::New { .. } => self.calls.push(e.clone()),
            E::Closure(k) => self.closures.push(*k),
            E::Throw(x) => self.thrown.push((**x).clone()),
            _ => {}
        }
    }
}

/// The variables pattern `p` binds.
pub(super) fn bound(p: &Pat) -> Vec<LocalId> {
    match &p.kind {
        PatKind::Binding(l, _) => vec![*l],
        PatKind::Variant { args: ps, .. } | PatKind::Tuple(ps) | PatKind::Or(ps) => {
            ps.iter().flat_map(bound).collect()
        }
        PatKind::Adt { fields } => fields.iter().flat_map(|(_, p)| bound(p)).collect(),
        PatKind::Array { elems, rest } => (elems.iter().flat_map(bound)).chain(*rest).collect(),
        PatKind::Some(p) => bound(p),
        PatKind::Wildcard | PatKind::Lit(_) | PatKind::None | PatKind::InstanceOf(_) => vec![],
    }
}

/// What an expression names.
#[derive(Default)]
pub(super) struct Mentions {
    pub(super) locals: Vec<LocalId>,
    pub(super) globals: Vec<(DefId, TyId)>,
    pub(super) closures: Vec<DefId>,
    pub(super) fns: Vec<DefId>,
    /// The functions called, with the types of the results; `None`: not known which.
    pub(super) calls: Vec<(Option<DefId>, TyId)>,
    /// The module variables called, with the types of the results.
    pub(super) called: Vec<(DefId, TyId)>,
}

impl Visit for Mentions {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Local(l, _) => self.locals.push(*l),
            E::Global(d) => self.globals.push((*d, e.ty)),
            E::Closure(k) => self.closures.push(*k),
            E::FnRef(d, _) => self.fns.push(*d),
            E::Call { callee, .. } => match callee {
                Callee::Def(d, _) => self.calls.push((Some(*d), e.ty)),
                Callee::Intrinsic(i) if of_args(i) => {}
                Callee::Indirect(f) if matches!(f.kind, E::Global(_)) => {
                    if let E::Global(g) = f.kind {
                        self.called.push((g, e.ty));
                    }
                }
                _ => self.calls.push((None, e.ty)),
            },
            _ => {}
        }
    }
}

/// Is what intrinsic `i` returns new, one of its arguments, or a part of one?
fn of_args(i: &I) -> bool {
    matches!(
        i,
        I::Clone
            | I::Share
            | I::Freeze
            | I::SpreadObject
            | I::SharedNew
            | I::SharedGet
            | I::ToAny
            | I::AnyTo
            | I::AnyToExact
            | I::ArrayWithCapacity
            | I::ArrayPop
            | I::ArrayRemove
            | I::ArrayTake
            | I::Spawn
            | I::PromiseAll
            | I::PromiseRace
            | I::PromiseAny
            | I::PromiseWiden
            | I::WorkerInstall
    )
}

pub(super) fn mentions(e: &Expr) -> Mentions {
    let mut m = Mentions::default();
    walk::expr(e, &mut m);
    m
}

/// Does body `f` assign local `l` as a whole?
pub(super) fn reassigns(f: &FnDef, l: LocalId) -> bool {
    struct Assigns(LocalId, bool);
    impl Visit for Assigns {
        fn expr(&mut self, e: &Expr) {
            if let E::Assign { place, .. } | E::CompoundAssign { place, .. } = &e.kind {
                if matches!(place.kind, E::Local(x, _) if x == self.0) {
                    self.1 = true;
                }
            }
        }
    }
    let mut v = Assigns(l, false);
    walk::block(&f.body.block, &mut v);
    v.1
}
