//! The numbers of a reload's program: those of the version before, for all the two have in common.
//!
//! A reload checks its edits in a copy of the kept check (`crate::kept`), so what the kept check has made keeps
//! its number. What comes after, the closures an edit adds and all the passes make, is numbered as it is made:
//! one closure more moves every number after it, and a kept lowering (velt_vir `lower/kept.rs`) goes by numbers.
//! [`align`] gives the finished program the numbers of the one before: a definition is the same by its kind, its
//! name and, where several have that name, what it is told from the others by; a type by what it is made of, in
//! the numbers of the version before. What is new comes after the end; what is gone stays in its place, where nothing
//! names it, but for a function, whose place is empty.
//!
//! Nothing is taken for the same on trust: [`align`] compares what it paired, in the numbers both have then, and
//! the lowering compares the types number by number. The check itself never sees these numbers: its next reload
//! starts from the kept check, and only an edit of literals, which is put into the finished program, is told them
//! ([`KeptNumbers`]).

use std::collections::VecDeque;

use rustc_hash::FxHashMap;

use crate::hir::numbers::Numbers;
use crate::hir::{Def, DefId, ImplDef, NewNumbers, Program, TyId, TyKind, TyTable};
use crate::interface::told_apart;
use crate::units::codec::{content_in_files, content_of};

/// So many empty places are left at most: with more, the numbers start anew, and the program is lowered whole.
const MOST_EMPTY: usize = 1_000;

/// The last version's numbers.
#[derive(Clone, Debug, Default)]
pub(crate) struct KeptNumbers {
    /// Of its definitions, by the check's; empty where they are the same.
    pub defs: Vec<DefId>,
}

/// What [`align`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Aligned {
    /// Did it give any number?
    pub moved: bool,
    /// How many places are empty, of definitions and types.
    pub empty: usize,
    /// Why nothing lowered of the version before can stay, all the same: the program is lowered whole.
    pub apart: Option<String>,
}

/// Gives `new`, a reload's program whose edits are in `files`, the numbers of `old`, the version before. What kept
/// them has the types `kept`: `old`'s, and after them its own, whose numbers a new type doesn't get. `Err`, and
/// `new` as it was: they start anew.
pub(crate) fn align(
    (old, kept): (&Program, &TyTable),
    new: &mut Program,
    files: &[velt_common::FileId],
) -> Result<(KeptNumbers, Aligned), String> {
    let first = first_moved(old, new);
    let same = first == new.defs.len() && first == old.defs.len() && same_types(old, new);
    if same && old.impls == new.impls {
        return Ok((KeptNumbers::default(), Aligned::default()));
    }
    let (defs, places) = pair_defs(old, new, first);
    let mut to = NewNumbers {
        defs,
        ..NewNumbers::default()
    };
    let types = pair_types(kept, new, &mut to)?;
    let empty = places - new.defs.len();
    if empty > MOST_EMPTY {
        return Err(format!("{empty} numbers are free: they start anew"));
    }
    let gone = left_alone(old, places, &to);
    let (impls, unpaired) = pair_impls(old, new, &to);
    to.impls = impls;
    new.number(&to, (places, types), (old, kept));
    let done = Aligned {
        moved: true,
        empty,
        apart: (gone.or(unpaired)).or_else(|| compare(old, new, first, files)),
    };
    Ok((KeptNumbers { defs: to.defs }, done))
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
        let mut was: FxHashMap<u64, VecDeque<usize>> = FxHashMap::default();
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

/// Finds the numbers of `new`'s types among `old` into `to`, whose definitions are found: how many places there
/// are then.
fn pair_types(old: &TyTable, new: &Program, to: &mut NewNumbers) -> Result<usize, String> {
    let mut free: FxHashMap<&TyKind, VecDeque<TyId>> = FxHashMap::default();
    for t in (0..old.len() as u32).map(TyId) {
        free.entry(old.kind(t)).or_default().push_back(t);
    }
    let mut places = old.len();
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

/// The first definition of `old` that `new` lacks and that can't stay in its place for the types that name it, as
/// its functions go with it.
fn left_alone(old: &Program, places: usize, to: &NewNumbers) -> Option<String> {
    let mut taken = vec![false; places];
    to.defs.iter().for_each(|d| taken[d.0 as usize] = true);
    let has_functions = |d: &Def| match d {
        Def::Adt(a) => {
            let own = [a.ctor, a.dispose, a.to_string, a.to_json, a.inspect];
            !a.vtable.is_empty() || !a.accessors.is_empty() || own.iter().any(Option::is_some)
        }
        Def::Interface(i) => i.methods.iter().any(|m| m.default.is_some()),
        _ => false,
    };
    let gone = taken.iter().zip(&old.defs).filter(|(taken, _)| !**taken);
    let found = gone.map(|(_, d)| d).find(|d| has_functions(d))?;
    Some(format!("`{}` is gone with its functions", name(found)))
}

/// What isn't the same of two programs with the same numbers, of all that a lowering kept from `old` goes by and
/// nobody compares elsewhere: what the types are made of, and from `first` on, where the
/// numbers were given by name, the code of the functions that no edit is in (`files`: theirs is lowered again). What
/// other code sees of a function is compared by name (`crate::interface`).
fn compare(
    old: &Program,
    new: &Program,
    first: usize,
    files: &[velt_common::FileId],
) -> Option<String> {
    // What is left of a closure nothing refers to; its name has its number in the check.
    let is_left = |name: &str| crate::interface::unnumbered(name).len() < name.len();
    let fields = |a: &crate::hir::AdtDef| -> Vec<(String, TyId)> {
        a.fields.iter().map(|f| (f.name.clone(), f.ty)).collect()
    };
    let same = |i: usize, was: &Def, now: &Def| match (was, now) {
        (Def::Absent, _) | (_, Def::Absent) => true,
        (Def::Fn(gone), Def::Fn(f)) => {
            i < first
                || files.contains(&f.span.file)
                || (is_left(&gone.name) && is_left(&f.name))
                || content_of(was) == content_of(now)
        }
        (Def::Adt(was), Def::Adt(now)) => was.base == now.base && fields(was) == fields(now),
        (Def::Enum(was), Def::Enum(now)) => {
            let of = |e: &crate::hir::EnumDef| -> Vec<(String, Vec<TyId>)> {
                let variants = e.variants.iter();
                variants
                    .map(|v| (v.name.clone(), v.payload.clone()))
                    .collect()
            };
            of(was) == of(now)
        }
        (Def::Interface(was), Def::Interface(now)) => {
            // (Where it is written moves with any line before it.)
            let parts = |d: &crate::hir::InterfaceDef| {
                let span = velt_common::Span::DUMMY;
                content_of(&crate::hir::InterfaceDef { span, ..d.clone() })
            };
            i < first || parts(was) == parts(now)
        }
        (Def::Global(was), Def::Global(now)) => was.ty == now.ty,
        _ => std::mem::discriminant(was) == std::mem::discriminant(now),
    };
    // (One of them has a stub of what no code of its version reaches, which lowering never reads.)
    let left_out = |i: usize| {
        let d = DefId(i as u32);
        old.unchecked.contains(&d) || new.unchecked.contains(&d)
    };
    let mut both = old.defs.iter().zip(&new.defs).enumerate();
    if let Some((_, (was, now))) = both.find(|(i, (was, now))| !same(*i, was, now) && !left_out(*i))
    {
        let (was, is) = (format!("{was:?}"), format!("{now:?}"));
        let (was, is) = crate::program::around_difference(&was, &is);
        return Some(format!(
            "`{}` is made of other parts: …{is}…, not …{was}…",
            name(now)
        ));
    }
    None
}

/// What isn't the same in `new`, which has the numbers of `old` ([`align`]), of the definitions, with the places
/// of what is written in them: then it isn't the program `old` is.
pub(crate) fn differs(old: &Program, new: &Program) -> Option<String> {
    let of_nobody = |i: usize, d: &Def| {
        let id = DefId(i as u32);
        let left =
            matches!(d, Def::Fn(f) if crate::interface::unnumbered(&f.name).len() < f.name.len());
        left || matches!(d, Def::Absent)
            || old.unchecked.contains(&id)
            || new.unchecked.contains(&id)
    };
    // A function of std's that the last version's edits took the last use of: nothing of `new` names it, as it would
    // have its own number for it, and the next version goes on from `new`, as from any without it ([`align`]).
    let unused = |was: &Def, now: &Def| matches!((was, now), (Def::Fn(f), Def::Absent) if f.name.starts_with("std/"));
    let absent = Def::Absent;
    for i in 0..old.defs.len().max(new.defs.len()) {
        velt_common::give_up::point();
        let (was, now) = (old.defs.get(i), new.defs.get(i));
        let (was, now) = (was.unwrap_or(&absent), now.unwrap_or(&absent));
        if of_nobody(i, was) && of_nobody(i, now)
            || unused(was, now)
            || content_in_files(was) == content_in_files(now)
        {
            continue;
        }
        let of = name(match now {
            Def::Absent => was,
            _ => now,
        });
        let (was, now) = (format!("{was:?}"), format!("{now:?}"));
        let (was, now) = crate::program::around_difference(&was, &now);
        return Some(format!(
            "`{of}` is made of other parts: …{now}…, not …{was}…"
        ));
    }
    None
}

/// The number of each of `new`'s implementations in `old`, what is new after the end, and why it can't be told by
/// them. The definitions and types they name have their numbers in `to`.
fn pair_impls(old: &Program, new: &Program, to: &NewNumbers) -> (Vec<u32>, Option<String>) {
    let mut now = new.impls.clone();
    now.iter_mut().for_each(|imp| imp.number(to));
    if now == old.impls {
        return (vec![], None);
    }
    // By what it is for, and then by all of it.
    let of = |imp: &ImplDef| (imp.iface, imp.ty);
    let mut free: FxHashMap<(DefId, TyId), Vec<u32>> = FxHashMap::default();
    for (i, imp) in (0u32..).zip(&old.impls) {
        free.entry(of(imp)).or_default().push(i);
    }
    let mut places = old.impls.len() as u32;
    let to_old: Vec<u32> = (now.iter())
        .map(|imp| {
            let same = free.get_mut(&of(imp)).and_then(|left| {
                let at = left.iter().position(|&i| old.impls[i as usize] == *imp)?;
                Some(left.remove(at))
            });
            same.unwrap_or_else(|| {
                places += 1;
                places - 1
            })
        })
        .collect();
    let why = |imp: &ImplDef, what: &str| {
        let of = (old.defs.get(imp.iface.0 as usize)).map_or("an interface", name);
        Some(format!("an implementation of `{of}` {what}"))
    };
    // One that is gone stays in its place: nothing is of its type any more, which is gone too, and the
    // functions it names are there.
    let stays: rustc_hash::FxHashSet<DefId> = to.defs.iter().copied().collect();
    let gone = free.values().flatten().map(|&i| &old.impls[i as usize]);
    for imp in gone {
        let of_gone = matches!(old.types.kind(imp.ty), TyKind::Adt(d, _) if !stays.contains(d));
        if !of_gone || !imp.methods.iter().all(|d| stays.contains(d)) {
            return (to_old, why(imp, "is gone"));
        }
    }
    // The first that fits a type is its implementation: of two that may fit one, the order is as it was.
    let mut before: FxHashMap<DefId, (u32, Vec<usize>)> = FxHashMap::default();
    for (i, (imp, &at)) in now.iter().zip(&to_old).enumerate() {
        let (last, those) = before.entry(imp.iface).or_default();
        let fits = |j: &usize| {
            to_old[*j] > at && (now[*j].generics > 0 || imp.generics > 0 || now[*j].ty == imp.ty)
        };
        if *last > at && those.iter().any(fits) {
            return (
                to_old,
                why(imp, "comes before another that may fit the same type"),
            );
        }
        *last = at.max(*last);
        those.push(i);
    }
    (to_old, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program with the definitions `names`, a type of each and one implementation for each of `of`: whose it is
    /// and what it has for a method.
    fn program(names: &[&str], of: &[(u32, u32)]) -> Program {
        let mut p = Program::default();
        for n in names {
            p.defs.push(Def::Enum(crate::hir::EnumDef {
                name: n.to_string(),
                generics: 0,
                variants: vec![],
                is_copy: true,
                is_union: false,
                span: velt_common::Span::new(velt_common::FileId(0), 0, 0),
            }));
        }
        let types: Vec<TyId> = (0..names.len() as u32)
            .map(|d| p.types.intern(TyKind::Adt(DefId(d), vec![])))
            .collect();
        p.impls = (of.iter())
            .map(|&(d, m)| ImplDef {
                ty: types[d as usize],
                generics: 0,
                iface: DefId(0),
                iface_args: vec![],
                methods: vec![DefId(m)],
            })
            .collect();
        p
    }

    fn paired(old: &Program, new: &Program) -> (Vec<u32>, Option<String>) {
        let (defs, places) = pair_defs(old, new, first_moved(old, new));
        let mut to = NewNumbers {
            defs,
            ..NewNumbers::default()
        };
        assert!(places >= old.defs.len());
        pair_types(&old.types, new, &mut to).expect("types");
        pair_impls(old, new, &to)
    }

    #[test]
    fn an_implementation_keeps_its_place() {
        let old = program(&["I", "A", "B"], &[(1, 0), (2, 0)]);
        // One more in front of them, whose class is new.
        let new = program(&["I", "New", "A", "B"], &[(1, 0), (2, 0), (3, 0)]);
        assert_eq!(paired(&old, &new), (vec![2, 0, 1], None));
        // One that goes with its class.
        let new = program(&["I", "B"], &[(1, 0)]);
        assert_eq!(paired(&old, &new), (vec![1], None));
        // The class is there without it.
        let new = program(&["I", "A", "B"], &[(2, 0)]);
        assert!(paired(&old, &new).1.is_some_and(|why| why.contains("gone")));
        // By another method.
        let new = program(&["I", "A", "B"], &[(1, 0), (2, 1)]);
        assert!(paired(&old, &new).1.is_some_and(|why| why.contains("gone")));
    }

    /// The same definition written elsewhere isn't the one that code was compiled from: its places name other lines.
    #[test]
    fn a_program_written_elsewhere_is_another() {
        let old = program(&["I", "A"], &[(1, 0)]);
        assert_eq!(differs(&old, &program(&["I", "A"], &[(1, 0)])), None);
        for (file, lo) in [(1, 1), (0, 2)] {
            let at = |file, lo| velt_common::Span::new(velt_common::FileId(file), lo, lo + 4);
            let of = |span| {
                let mut p = program(&["I"], &[]);
                p.defs.push(Def::Enum(crate::hir::EnumDef {
                    name: "A".into(),
                    generics: 0,
                    variants: vec![],
                    is_copy: true,
                    is_union: false,
                    span,
                }));
                p
            };
            let why = differs(&of(at(0, 1)), &of(at(file, lo)));
            assert!(why.is_some_and(|why| why.starts_with("`A`")), "{file} {lo}");
        }
        let more = differs(&old, &program(&["I", "A", "B"], &[(1, 0)]));
        assert!(more.is_some_and(|why| why.starts_with("`B`")));
    }
}
