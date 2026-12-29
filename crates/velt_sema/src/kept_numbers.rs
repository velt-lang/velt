//! The numbers of a reload's program: those of the version before, for all the two have in common.
//!
//! A reload checks its edits in a copy of the kept check (`crate::kept`), so what the kept check has made keeps
//! its number. What comes after, the closures an edit adds and all the passes make, is numbered as it is made:
//! one closure more moves every number after it, and a kept lowering (velt_vir `lower/kept.rs`) goes by numbers.
//! [`align`] gives the finished program the numbers of the one before: a definition is the same by its kind, its
//! name and, where several have that name, what it is told from the others by; a type by what it is made of, in
//! the numbers of the version before. What is new comes after the end; what is gone stays in its place, where nothing names it, but for a function,
//! whose place is empty.
//!
//! Nothing is taken for the same on trust: [`align`] compares what it paired, in the numbers both have then, and
//! the lowering compares the types number by number. The check itself never sees these numbers: its next reload
//! starts from the kept check, and only an edit of literals, which is put into the finished program, is told them
//! ([`KeptNumbers`]).

use rustc_hash::FxHashMap;

use crate::hir::numbers::Numbers;
use crate::hir::{Def, DefId, NewNumbers, Program, TyId, TyKind};
use crate::interface::told_apart;
use crate::units::codec::content_of;

/// So many empty places are left at most: with more, the numbers start anew, and the program is lowered whole.
const MOST_EMPTY: usize = 1_000;

/// The last version's numbers.
#[derive(Clone, Debug, Default)]
pub(crate) struct KeptNumbers {
    /// Of its definitions, by the check's; empty where they are the same.
    pub defs: Vec<DefId>,
}

/// What [`align`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Aligned {
    /// Did it give any number?
    pub moved: bool,
    /// How many places are empty, of definitions and types.
    pub empty: usize,
}

/// Gives `new`, a reload's program, the numbers of `old`, the version before. `Err`, and
/// `new` as it was: they can't be told to be the same.
pub(crate) fn align(
    old: &Program,
    new: &mut Program,
) -> Result<(KeptNumbers, Aligned), String> {
    let first = first_moved(old, new);
    if first == new.defs.len() && first == old.defs.len() && same_types(old, new) {
        return Ok((KeptNumbers::default(), Aligned::default()));
    }
    let (defs, places) = pair_defs(old, new, first);
    let mut to = NewNumbers {
        defs,
        types: vec![],
    };
    let types = pair_types(old, new, &mut to)?;
    let empty = (places - new.defs.len()) + (types - new.types.len());
    if empty > MOST_EMPTY {
        return Err(format!("{empty} numbers are free: they start anew"));
    }
    compare(old, new, first, &to)?;
    left_alone(old, places, &to)?;
    new.number(&to, (places, types), old);
    let numbers = KeptNumbers { defs: to.defs };
    Ok((numbers, Aligned { moved: true, empty }))
}

/// The first definition that isn't, by kind and name, the same in both.
fn first_moved(old: &Program, new: &Program) -> usize {
    let same = |(a, b): &(&Def, &Def)| {
        std::mem::discriminant(*a) == std::mem::discriminant(*b) && name(a) == name(b)
    };
    old.defs.iter().zip(&new.defs).take_while(same).count()
}

fn same_types(old: &Program, new: &Program) -> bool {
    old.types.len() == new.types.len()
        && (0..new.types.len() as u32).all(|i| old.types.kind(TyId(i)) == new.types.kind(TyId(i)))
}

fn name(d: &Def) -> &str {
    match d {
        Def::Fn(f) => crate::interface::unnumbered(&f.name),
        Def::ExternFn(f) => &f.name,
        Def::Adt(a) => &a.name,
        Def::Enum(e) => &e.name,
        Def::Global(g) => &g.name,
        Def::Interface(i) => &i.name,
        Def::Absent => "",
    }
}

/// The number of each of `new`'s definitions in `old`, from `first` on, and how many places there are then.
fn pair_defs(old: &Program, new: &Program, first: usize) -> (Vec<DefId>, usize) {
    let by_name = |p: &Program| {
        let mut out: FxHashMap<_, Vec<usize>> = FxHashMap::default();
        for (i, d) in p.defs.iter().enumerate().skip(first) {
            if !matches!(d, Def::Absent) {
                let of = (std::mem::discriminant(d), name(d).to_string());
                out.entry(of).or_default().push(i);
            }
        }
        out
    };
    let (was, now) = (by_name(old), by_name(new));
    let mut to: Vec<Option<DefId>> = (0..new.defs.len())
        .map(|i| (i < first).then_some(DefId(i as u32)))
        .collect();
    let mut more: (Vec<usize>, Vec<usize>) = Default::default();
    for (of, now) in &now {
        let Some(was) = was.get(of) else { continue };
        match (was.as_slice(), now.as_slice()) {
            ([w], [n]) => to[*n] = Some(DefId(*w as u32)),
            _ => {
                more.0.extend(was);
                more.1.extend(now);
            }
        }
    }
    // Several of a name: by what tells them apart, in the order they have.
    if !more.0.is_empty() {
        let mut was: FxHashMap<u64, std::collections::VecDeque<usize>> = FxHashMap::default();
        more.0.sort_unstable();
        more.1.sort_unstable();
        for (i, h) in told_apart(old, &more.0) {
            was.entry(h).or_default().push_back(i);
        }
        for (i, h) in told_apart(new, &more.1) {
            let found = was.get_mut(&h).and_then(|w| w.pop_front());
            to[i] = found.map(|w| DefId(w as u32));
        }
    }
    let mut places = old.defs.len();
    let to = (to.into_iter())
        .map(|t| {
            t.unwrap_or_else(|| {
                places += 1;
                DefId(places as u32 - 1)
            })
        })
        .collect();
    (to, places)
}

/// Finds the numbers of `new`'s types in `old` into `to`, whose definitions are found: how many places there
/// are then.
fn pair_types(
    old: &Program,
    new: &Program,
    to: &mut NewNumbers,
) -> Result<usize, String> {
    let mut free: FxHashMap<&TyKind, std::collections::VecDeque<TyId>> = FxHashMap::default();
    for t in (0..old.types.len() as u32).map(TyId) {
        free.entry(old.types.kind(t)).or_default().push_back(t);
    }
    let mut places = old.types.len();
    for i in 0..new.types.len() {
        let mut kind = new.types.kind(TyId(i as u32)).clone();
        if (crate::types::children(&kind).iter()).any(|t| t.0 as usize >= i) {
            return Err("a type made of a later one".into());
        }
        kind.number(to);
        let found = free.get_mut(&kind).and_then(|w| {
            // Of several that are the same, the one in its place.
            let at = w.iter().position(|t| t.0 as usize == i).unwrap_or(0);
            w.remove(at)
        });
        to.types.push(found.unwrap_or_else(|| {
            places += 1;
            TyId(places as u32 - 1)
        }));
    }
    Ok(places)
}

/// Can the definitions of `old` that `new` lacks stay in their places, for the types that name them? Not one whose
/// functions go with it.
fn left_alone(old: &Program, places: usize, to: &NewNumbers) -> Result<(), String> {
    let mut taken = vec![false; places];
    to.defs.iter().for_each(|d| taken[d.0 as usize] = true);
    for (_, d) in taken.iter().zip(&old.defs).filter(|(taken, _)| !**taken) {
        let has_functions = match d {
            Def::Adt(a) => {
                let own = [a.ctor, a.dispose, a.to_string, a.to_json, a.inspect];
                !a.vtable.is_empty() || !a.accessors.is_empty() || own.iter().any(Option::is_some)
            }
            Def::Interface(i) => i.methods.iter().any(|m| m.default.is_some()),
            _ => false,
        };
        if has_functions {
            return Err(format!("`{}` is gone with its functions", name(d)));
        }
    }
    Ok(())
}

/// Are the definitions from `first` on that were paired the same, in the numbers `to`? A function in the edited
/// files is lowered again whatever it is, and has another place: only what its callers go by is asked elsewhere
/// (`crate::interface`).
fn compare(old: &Program, new: &Program, first: usize, to: &NewNumbers) -> Result<(), String> {
    for (i, now) in new.defs.iter().enumerate() {
        let at = to.defs[i].0 as usize;
        let Some(was) = old.defs.get(at) else { continue };
        let same = match (was, now) {
            (Def::Fn(_), Def::Fn(_)) | (Def::Absent, _) | (_, Def::Absent) => true,
            _ if i < first && !matches!(now, Def::Enum(_)) => true,
            (Def::Adt(was), Def::Adt(now)) => {
                let of = |a: &crate::hir::AdtDef| -> Vec<(String, TyId)> {
                    a.fields.iter().map(|f| (f.name.clone(), f.ty)).collect()
                };
                let mut now = (of(now), now.base);
                now.0.number(to);
                now.1.number(to);
                (of(was), was.base) == now
            }
            (Def::Enum(was), Def::Enum(now)) => {
                let of = |e: &crate::hir::EnumDef| -> Vec<(String, Vec<TyId>)> {
                    (e.variants.iter())
                        .map(|v| (v.name.clone(), v.payload.clone()))
                        .collect()
                };
                let mut now = of(now);
                now.number(to);
                of(was) == now
            }
            (Def::Interface(was), Def::Interface(now)) => {
                let mut now = now.clone();
                now.number(to);
                content_of(was) == content_of(&now)
            }
            (Def::Global(was), Def::Global(now)) => {
                let mut ty = now.ty;
                ty.number(to);
                was.ty == ty
            }
            _ => std::mem::discriminant(was) == std::mem::discriminant(now),
        };
        if !same {
            return Err(format!("`{}` is made of other parts", name(now)));
        }
    }
    let mut impls = new.impls.clone();
    impls.number(to);
    let as_before = impls.len() == old.impls.len()
        && (impls.iter().zip(&old.impls)).all(|(a, b)| content_of(a) == content_of(b));
    if !as_before {
        return Err("other implementations, or in another order".into());
    }
    Ok(())
}
