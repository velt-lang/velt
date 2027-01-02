//! Types that are one but for what the functions in them throw. A function type written without
//! `throws` has an error type of its own at each place it is written (`crate::throws::fn_types`),
//! so two inline spellings of one record or object type are two types to the interner, while a
//! value of one is a value of the other: a write to a `Record<string, (n: number) => string>` may
//! be to any record of that type, however it is spelled there.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{AdtKind, DefId, TyId, TyKind};

/// Are `a` and `b` object types written out whose fields have other names? Then they are no one
/// type, however they are compared: most pairs a program asks about, told before their fields are.
pub(super) fn other_names(cx: &Ctx, a: TyId, b: TyId) -> bool {
    let anon = |t: TyId| match *cx.ty.kind(t) {
        TyKind::Adt(d, _) => cx.adt(d).filter(|x| x.kind == AdtKind::Anon),
        _ => None,
    };
    let (Some(x), Some(y)) = (anon(a), anon(b)) else {
        return false;
    };
    x.fields.len() != y.fields.len()
        || (x.fields.iter()).any(|f| !y.fields.iter().any(|g| f.name == g.name))
}

/// Comparisons during one search for frozen peers. A child of many such
/// types (the same two nested generic arguments, for instance) need only be
/// compared once. No answers live across changes to the definitions.
#[derive(Default)]
pub(crate) struct Answers {
    pairs: FxHashMap<(TyId, TyId), bool>,
    fields: FxHashMap<(TyId, TyId), TyId>,
    sites: (usize, usize),
    recursive: bool,
}

impl Answers {
    fn sites(cx: &Ctx) -> (usize, usize) {
        (cx.type_level.op_sites.len(), cx.type_level.op_modules.len())
    }

    fn begin(&mut self, cx: &Ctx) {
        // subst also carries the places of type operations. Replay those calls
        // if there are new places to carry. They are only added in this pass.
        self.recursive = false;
        let sites = Self::sites(cx);
        if self.sites != sites {
            self.pairs.clear();
            self.fields.clear();
            self.sites = sites;
        }
        // A wide family can ask about quadratically many different pairs.
        // Keep at most a table of the program's size between comparisons.
        if self.pairs.len() > cx.ty.table.len() {
            self.pairs.clear();
        }
    }
}

/// Are `a` and `b` one type but for what the functions in them throw? Not for two constructor
/// types (`new (n: number) => A`): a constructor value is the class whichever type it is given,
/// so a conversion of one has no copy anyone could tell.
pub(super) fn one_but_throws(
    cx: &mut Ctx,
    a: TyId,
    b: TyId,
    mut answers: Option<&mut Answers>,
) -> bool {
    if cx.is_ctor_type(a) {
        return false;
    }
    if let Some(known) = &mut answers {
        known.begin(cx);
    }
    let mut asked = FxHashSet::default();
    if !alike(cx, a, b, &mut asked, &mut answers) {
        return false;
    }
    // A recursive comparison may succeed only by assuming its parent.
    // Publish the remaining answers together once the root has succeeded.
    if let Some(known) = answers.filter(|m| m.recursive) {
        known.pairs.extend(asked.into_iter().map(|p| (p, true)));
    }
    true
}

/// [`one_but_throws`] of any two types. `asked`: the pairs compared already, or being compared
/// (recursive types). One that differed ended the whole comparison, so each is compared once,
/// however many ways lead to it.
fn alike(
    cx: &mut Ctx,
    a: TyId,
    b: TyId,
    asked: &mut FxHashSet<(TyId, TyId)>,
    answers: &mut Option<&mut Answers>,
) -> bool {
    if a == b {
        return true;
    }
    if let Some(&known) = answers
        .as_ref()
        .filter(|m| m.sites == Answers::sites(cx))
        .and_then(|m| m.pairs.get(&(a, b)))
    {
        return known;
    }
    if !asked.insert((a, b)) {
        if let Some(known) = answers {
            known.recursive = true;
        }
        return true;
    }
    let same = compare(cx, a, b, asked, answers);
    if let Some(known) = answers {
        // Until the first assumption, a child stands on its own even if
        // a sibling later differs. A mismatch is always conclusive.
        if !same || !known.recursive {
            known.pairs.insert((a, b), same);
        }
    }
    same
}

fn compare(
    cx: &mut Ctx,
    a: TyId,
    b: TyId,
    asked: &mut FxHashSet<(TyId, TyId)>,
    answers: &mut Option<&mut Answers>,
) -> bool {
    crate::check_work::add_alike_pair();
    let (ka, kb) = (cx.ty.kind(a), cx.ty.kind(b));
    if std::mem::discriminant(ka) != std::mem::discriminant(kb) {
        return false;
    }
    let pairs = match (ka, kb) {
        (TyKind::Adt(d, x), TyKind::Adt(e, y)) if d != e => {
            if !same_names(cx, *d, *e) {
                return false;
            }
            let (d, e, x, y) = (*d, *e, x.clone(), y.clone());
            let (xs, ys) = (cx.anon_field_tys(d), cx.anon_field_tys(e));
            // The same instantiated field is compared with many others.
            // Substitute in the original order, left then right for each field.
            let mut field = |t, f, args: &[TyId]| match answers {
                Some(known) if known.sites == Answers::sites(cx) => *known
                    .fields
                    .entry((t, f))
                    .or_insert_with(|| cx.subst(f, args)),
                _ => cx.subst(f, args),
            };
            (xs.into_iter().zip(ys))
                .map(|(f, g)| (field(a, f, &x), field(b, g, &y)))
                .collect()
        }
        _ => {
            let ((sa, ca), (sb, cb)) = (parts(cx, ka), parts(cx, kb));
            if sa != sb {
                return false;
            }
            ca.into_iter().zip(cb).collect::<Vec<_>>()
        }
    };
    pairs
        .into_iter()
        .all(|(x, y)| alike(cx, x, y, asked, answers))
}

/// What two types that are [`one_but_throws`] have the same of.
#[derive(PartialEq, Eq, Hash)]
pub(super) enum Shape {
    /// The fields of an object type written out ([`same_names`]).
    Fields(Vec<(String, bool)>),
    /// Any other type, with `never` for the types in it.
    Kind(TyKind),
}

/// The [`Shape`] of `t`.
pub(super) fn shape(cx: &Ctx, t: TyId) -> Shape {
    let kind = cx.ty.kind(t);
    if let TyKind::Adt(d, _) = kind {
        if let Some(a) = cx.adt(*d).filter(|a| a.kind == AdtKind::Anon) {
            let fields = a.fields.iter().map(|f| (f.name.clone(), f.optional));
            return Shape::Fields(fields.collect());
        }
    }
    Shape::Kind(parts(cx, kind).0)
}

/// `k` with `never` for the types in it, and those types but what a function or promise throws.
fn parts(cx: &Ctx, k: &TyKind) -> (TyKind, Vec<TyId>) {
    let never = cx.ty.never;
    let mut k = k.clone();
    if let TyKind::FnPtr { throws: e, .. } | TyKind::Promise(_, e) = &mut k {
        *e = never;
    }
    let mut out = vec![];
    let shape = crate::types::map_children(&k, &mut |x| {
        out.push(x);
        never
    });
    (shape, out)
}

/// Are `a` and `b` object types written out, with the same fields?
fn same_names(cx: &Ctx, a: DefId, b: DefId) -> bool {
    let anon = |d: DefId| cx.adt(d).filter(|x| x.kind == AdtKind::Anon);
    let (Some(x), Some(y)) = (anon(a), anon(b)) else {
        return false;
    };
    x.fields.len() == y.fields.len()
        && (x.fields.iter().zip(&y.fields))
            .all(|(f, g)| (&f.name, f.optional) == (&g.name, g.optional))
}

/// Comparing A with B has reached A[] and B[] in the first field of the
/// two recursive objects. The second field will prove A and B different.
#[test]
fn an_assumed_pair_is_not_an_answer() {
    let mut cx = Ctx::new(&[], 0);
    let (a, b) = (cx.ty.f64, cx.ty.i32);
    let (xs, ys) = (cx.ty.array(a), cx.ty.array(b));
    let mut known = Answers::default();
    let mut assuming = FxHashSet::default();
    assuming.insert((a, b));
    assert!(alike(&mut cx, xs, ys, &mut assuming, &mut Some(&mut known)));
    assert!(!known.pairs.contains_key(&(xs, ys)));
    // A fresh question about the arrays must still compare their elements.
    assert!(!one_but_throws(&mut cx, xs, ys, Some(&mut known)));
}
