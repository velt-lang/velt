//! What the values of a type may hold, for the walks that look for changes of a captured value
//! ([`super::reach`]). Facts of the types alone: found once for all the walks of a pass, whichever
//! closure they are of (#7066). A program whose classes refer to each other gives nearly every
//! type the same large set, which each closure's walk found again.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

use super::changes::Memo;
use super::reach::{open, plain, sharing};
use super::replies::Question;
use super::types;

/// The types a value of a type may be or hold.
pub(super) struct Held {
    pub(super) types: FxHashSet<TyId>,
    /// One of them may be of any type ([`open`]).
    open: bool,
    /// One of them is a promise, whose type doesn't say what it rejects with
    /// ([`super::rejected`]).
    pub(super) promise: bool,
}

/// One type as part of another.
#[derive(Clone)]
struct Part {
    /// What a value of it is made of: nothing where it is shared ([`sharing`]), as that is no part of a
    /// copy.
    of: Rc<[TyId]>,
    open: bool,
}

type Data = FxHashMap<(TyId, bool), Option<Rc<Vec<TyId>>>>;

/// What was found so far. Kept for one pass: nothing it reads changes within one.
#[derive(Default)]
pub(super) struct HeldTypes {
    held: RefCell<FxHashMap<TyId, Rc<Held>>>,
    /// Can a value of the first type hold one of the second, by [`Memo::exact`]?
    can_hold: RefCell<FxHashMap<(TyId, TyId, bool), bool>>,
    /// Is a value of the type changed in place for all who hold it ([`sharing`])? Each expression of a
    /// body is asked, and the answer looks through all the type holds.
    shares: RefCell<FxHashMap<TyId, bool>>,
    /// Each type met in one: one step of `held`.
    parts: RefCell<FxHashMap<TyId, Part>>,
    /// The types of the values one of a type holds that can change (`super::passed::data`, also by
    /// its `out`); `None`: any.
    pub(super) data: RefCell<Data>,
    /// The types that implement each interface.
    impls: OnceCell<FxHashMap<DefId, Vec<TyId>>>,
    /// What the program's errors hold ([`super::rejected`]); `None`: anything.
    pub(super) thrown: OnceCell<Option<Rc<[TyId]>>>,
}

/// Can a value of type `part` (a part of a new value) be, or hold, a value of type `root` or
/// something it holds? A type parameter or an `any` may hold anything.
pub(super) fn can_hold(cx: &mut Ctx, part: TyId, root: TyId, memo: &Memo) -> bool {
    let b = holds(cx, part, root, memo);
    if let Some(s) = &memo.settled {
        s.ask(root, Question::Holds(part), b);
    }
    b
}

/// [`can_hold`], not noted as asked by the walk under way.
pub(super) fn holds(cx: &mut Ctx, part: TyId, root: TyId, memo: &Memo) -> bool {
    let key = (part, root, memo.exact);
    if let Some(&b) = memo.types.can_hold.borrow().get(&key) {
        return b;
    }
    let b = holds_part(cx, part, root, memo);
    memo.types.can_hold.borrow_mut().insert(key, b);
    b
}

fn holds_part(cx: &mut Ctx, part: TyId, root: TyId, memo: &Memo) -> bool {
    let from_part = held_types(cx, part, memo);
    if !memo.exact && from_part.open {
        return true;
    }
    let from_root = held_types(cx, root, memo);
    if !memo.exact && from_root.open {
        return true;
    }
    let mut both = from_part.types.intersection(&from_root.types);
    both.any(|&t| !plain(cx, t) && !open(cx, t))
}

/// [`sharing`], found once for each type.
pub(super) fn shares(cx: &mut Ctx, t: TyId, memo: &Memo) -> bool {
    if let Some(&b) = memo.types.shares.borrow().get(&t) {
        return b;
    }
    let b = sharing(cx, t);
    memo.types.shares.borrow_mut().insert(t, b);
    b
}

/// The types a value of type `t` may be or hold, through fields (also of subclasses), elements,
/// entries, union members and interface implementations.
pub(super) fn held_types(cx: &mut Ctx, t: TyId, memo: &Memo) -> Rc<Held> {
    let kept = &memo.types;
    if let Some(s) = kept.held.borrow().get(&t) {
        return s.clone();
    }
    let mut held = Held {
        types: FxHashSet::default(),
        open: open(cx, t),
        promise: promise(cx, t),
    };
    held.types.insert(t);
    // What a `shared` value holds is followed when it is asked for itself.
    let mut work = kept.parts(cx, t);
    while let Some(x) = work.pop() {
        if !held.types.insert(x) {
            continue;
        }
        let known = kept.parts.borrow().get(&x).cloned();
        let part = known.unwrap_or_else(|| {
            let of = match shares(cx, x, memo) {
                true => vec![],
                false => kept.parts(cx, x),
            };
            let part = Part {
                of: of.into(),
                open: open(cx, x),
            };
            kept.parts.borrow_mut().insert(x, part.clone());
            part
        });
        crate::check_work::add_held_part();
        held.open |= part.open;
        held.promise |= !part.of.is_empty() && promise(cx, x);
        work.extend(part.of.iter());
    }
    let held = Rc::new(held);
    kept.held.borrow_mut().insert(t, held.clone());
    held
}

/// Is `t` a promise whose type doesn't say what it rejects with?
fn promise(cx: &Ctx, t: TyId) -> bool {
    matches!(cx.ty.kind(t), TyKind::Promise(_, e) if cx.hides_thrown(*e))
}

impl HeldTypes {
    /// The types a value of `t` is made of: one step.
    fn parts(&self, cx: &mut Ctx, t: TyId) -> Vec<TyId> {
        match cx.ty.kind(t).clone() {
            TyKind::Adt(d, _) => {
                let below = cx.local_async.below(cx);
                let below = below.get(&d).map_or(&[][..], |b| b);
                types::held_parts(cx, t, below)
            }
            TyKind::Dyn(iface, _) => {
                let impls = self.impls.get_or_init(|| implementations(cx));
                impls.get(&iface).cloned().unwrap_or_default()
            }
            _ => types::held_parts(cx, t, &[]),
        }
    }
}

/// The types that implement each interface.
fn implementations(cx: &Ctx) -> FxHashMap<DefId, Vec<TyId>> {
    let mut out: FxHashMap<DefId, Vec<TyId>> = FxHashMap::default();
    for i in cx.impls.iter().filter(|i| cx.has_impl(i)) {
        out.entry(i.iface).or_default().push(i.ty);
    }
    out
}
