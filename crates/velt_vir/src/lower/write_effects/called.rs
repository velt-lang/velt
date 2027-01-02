//! Which function a call through a module variable runs: an arrow the variable holds, itself or in an object
//! literal that is only read by its fields.

use std::cell::OnceCell;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{self, Intrinsic};

use crate::lower::module_state::{walk_block_all, walk_expr_all};
use crate::lower::record::{self, Overview};
use crate::lower::whole::Whole;

/// A module variable, or a field reached from it by field reads (`ops.math.next`).
type Path = (hir::DefId, Vec<u32>);

/// The path `e` reads.
fn path(e: &hir::Expr) -> Option<Path> {
    match &e.kind {
        hir::ExprKind::Global(d) => Some((*d, vec![])),
        hir::ExprKind::Field { base, index, .. } => {
            let (d, mut fields) = path(base)?;
            fields.push(*index);
            Some((d, fields))
        }
        _ => None,
    }
}

/// What a function value that is called is read from.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Target {
    /// The function itself.
    Fn(hir::DefId),
    Read(Path),
    Unknown,
}

impl Target {
    pub(super) fn of(mut f: &hir::Expr) -> Target {
        loop {
            f = match &f.kind {
                hir::ExprKind::Closure(d) | hir::ExprKind::FnRef(d, _) => return Target::Fn(*d),
                // The same function, held twice.
                hir::ExprKind::Call {
                    callee: hir::Callee::Intrinsic(Intrinsic::Share),
                    args,
                } => match args.first() {
                    Some(x) => x,
                    None => return Target::Unknown,
                },
                _ => return path(f).map_or(Target::Unknown, Target::Read),
            };
        }
    }
}

/// What tells which function a call through a module variable runs.
#[derive(Default)]
pub(super) struct Fixed {
    /// The variables assigned as a whole somewhere.
    pub(super) assigned: FxHashSet<hir::DefId>,
    /// The paths used otherwise than to read a field, with how often: another name may write into the
    /// object. Asked only of an object that a called function is read from: few programs have one.
    pub(super) given: OnceCell<Uses>,
}

/// How often each path is used ([`other_uses`]), of those that are.
pub(super) type Uses = FxHashMap<Path, i32>;

impl Fixed {
    pub(super) fn given(&self, hir: Whole<'_>) -> &Uses {
        self.given.get_or_init(|| {
            // Found once for all functions: not a question of the one that asks first.
            record::table(|o| given_paths(hir, o))
        })
    }

    /// The function a call of `f` runs, where `f` reads a module variable that holds an arrow
    /// (`const next = (i: number) => …`), or a field of the object literal one holds
    /// (`const ops = { next }`).
    pub(super) fn called(&self, hir: Whole<'_>, f: &hir::Expr) -> Option<hir::DefId> {
        self.runs(hir, Target::of(f))
    }

    pub(super) fn runs(&self, hir: Whole<'_>, mut f: Target) -> Option<hir::DefId> {
        // A constant initialized with another: each step goes to one written before.
        for _ in 0..8 {
            f = match f {
                Target::Fn(d) => return Some(d),
                Target::Read(p) => Target::of(self.value(hir, p)?),
                Target::Unknown => return None,
            };
        }
        None
    }

    /// The expression whose value the path reads, where no code changes it.
    fn value<'h>(&self, hir: Whole<'h>, (d, fields): Path) -> Option<&'h hir::Expr> {
        let hir::Def::Global(g) = hir.def(d) else {
            return None;
        };
        if self.assigned.contains(&d) {
            return None;
        }
        let mut at = &g.init;
        let mut object = (d, vec![]);
        for i in fields {
            let hir::ExprKind::AdtLit {
                fields,
                spread: None,
                ..
            } = &at.kind
            else {
                return None;
            };
            if self.given(hir).contains_key(&object) {
                return None;
            }
            at = fields.get(i as usize)?;
            object.1.push(i);
        }
        Some(at)
    }
}

/// [`Fixed::given`].
fn given_paths(hir: Whole<'_>, o: Overview<'_>) -> Uses {
    let mut uses = Uses::default();
    for def in hir.all_defs(o) {
        uses_in(def, &mut uses);
    }
    uses.retain(|_, n| *n != 0);
    uses
}

/// [`given_paths`] of the program `new`, in which only the definitions `again` may be others than in `old`,
/// which had `was`; `None`: the same.
pub(super) fn given_again(
    was: &Uses,
    (old, new, o): (Whole<'_>, Whole<'_>, Overview<'_>),
    again: &[hir::DefId],
) -> Option<Uses> {
    let mut change = Uses::default();
    let defs = |hir: Whole<'_>, uses: &mut Uses| {
        let all = hir.all_defs(o);
        for def in again.iter().filter_map(|d| all.get(d.0 as usize)) {
            uses_in(def, uses);
        }
    };
    defs(old, &mut change);
    change.values_mut().for_each(|n| *n = -*n);
    defs(new, &mut change);
    change.retain(|_, n| *n != 0);
    if change.is_empty() {
        return None;
    }
    let mut now = was.clone();
    for (path, n) in change {
        *now.entry(path).or_default() += n;
    }
    now.retain(|_, n| *n != 0);
    Some(now)
}

/// Have the two the same paths, but for variables that only one of the programs has (`own`), which no other
/// code names?
pub(super) fn same_paths(a: &Uses, b: &Uses, own: impl Fn(hir::DefId) -> bool) -> bool {
    let within = |a: &Uses, b: &Uses| a.keys().all(|p| b.contains_key(p) || own(p.0));
    within(a, b) && within(b, a)
}

/// Counts in `uses` those of `def`'s code ([`other_uses`]).
fn uses_in(def: &hir::Def, uses: &mut Uses) {
    let mut f = |e: &hir::Expr| other_uses(e, uses);
    match def {
        hir::Def::Fn(d) => walk_block_all(&d.body.block, &mut f),
        hir::Def::Global(g) => walk_expr_all(&g.init, &mut f),
        hir::Def::Adt(a) => {
            for x in a.fields.iter().filter_map(|f| f.default.as_ref()) {
                walk_expr_all(x, &mut f);
            }
            for x in &a.inherited_inits {
                walk_expr_all(&x.init, &mut f);
            }
        }
        _ => {}
    }
}

/// Count in `uses` the uses of each path in `e` (itself, not its parts) other than to read a
/// field: each use, less those as the object of a field that is read.
fn other_uses(e: &hir::Expr, uses: &mut Uses) {
    use hir::ExprKind as H;
    // The object of the field `e` is.
    let object = |e: &hir::Expr| match &e.kind {
        H::Field { base, mode, .. } if *mode != hir::UseMode::BorrowMut => path(base),
        _ => None,
    };
    if let H::Assign { place, .. } | H::CompoundAssign { place, .. } = &e.kind {
        if let Some(p) = object(place) {
            *uses.entry(p).or_default() += 1;
        }
    }
    if let Some(p) = path(e) {
        *uses.entry(p).or_default() += 1;
    }
    if let Some(p) = object(e) {
        *uses.entry(p).or_default() -= 1;
    }
}
