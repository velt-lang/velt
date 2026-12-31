//! What the whole program says: which variables are assigned, and into which types something
//! writes after they are made. In doubt a type is written into.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::hir::{
    AdtKind, Callee, Def, DefId, Expr, ExprKind as E, FnDef, LocalId, Program, Stmt, StmtKind as S,
    TyId, TyKind, UseMode,
};
use crate::visit_ref::{self, Visit};

pub(super) fn of_std(name: &str) -> bool {
    name.starts_with("std/")
}

pub(super) fn fn_name(p: &Program, d: DefId) -> &str {
    match p.defs.get(d.0 as usize) {
        Some(Def::Fn(f)) => &f.name,
        Some(Def::ExternFn(f)) => &f.name,
        _ => "",
    }
}

/// Is `name`, qualified by its module, the function or class `wanted`?
pub(super) fn is_named(name: &str, wanted: &str) -> bool {
    name.strip_suffix(wanted)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with("::"))
}

/// `e` without the conversions around it that keep the value.
pub(super) fn bare(e: &Expr) -> &Expr {
    match &e.kind {
        E::WrapSome(x) | E::Upcast(x) | E::Cast(x) => bare(x),
        E::ToDyn { expr, .. } => bare(expr),
        _ => e,
    }
}

/// How the outermost node of place `e` is used.
pub(super) fn changes(e: &Expr) -> bool {
    matches!(
        &e.kind,
        E::Local(_, UseMode::BorrowMut)
            | E::Field {
                mode: UseMode::BorrowMut,
                ..
            }
            | E::Index {
                mode: UseMode::BorrowMut,
                ..
            }
            | E::UnwrapSome(_, UseMode::BorrowMut)
            | E::UnwrapVariant {
                mode: UseMode::BorrowMut,
                ..
            }
    )
}

/// The variable a place starts in.
pub(super) fn root_local(e: &Expr) -> Option<LocalId> {
    match &e.kind {
        E::Local(l, _) => Some(*l),
        E::Field { base, .. } | E::Index { base, .. } => root_local(base),
        E::UnwrapSome(x, _) | E::Upcast(x) | E::Downcast(x) => root_local(x),
        E::UnwrapVariant { expr, .. } => root_local(expr),
        _ => None,
    }
}

pub(super) struct Facts {
    /// The variables something assigns after they are declared, each as its outermost function
    /// has it.
    assigned: FxHashSet<(DefId, LocalId)>,
    /// The function each function literal is written in.
    parents: FxHashMap<DefId, DefId>,
    /// Arrays, maps and other values changed in place.
    changed: FxHashSet<TyId>,
    /// The fields of each object type that some code writes, other than a constructor its own;
    /// `*` is any.
    written: FxHashMap<DefId, FxHashSet<String>>,
    /// The variables of modules that some code assigns or changes in place.
    globals: FxHashSet<DefId>,
}

const ANY: &str = "*";

impl Facts {
    pub fn of(p: &Program) -> Facts {
        let mut facts = Facts {
            assigned: FxHashSet::default(),
            parents: FxHashMap::default(),
            changed: FxHashSet::default(),
            written: FxHashMap::default(),
            globals: FxHashSet::default(),
        };
        let own = |f: &FnDef| !of_std(&f.name);
        for (i, d) in p.defs.iter().enumerate() {
            if let Def::Fn(f) = d {
                let mut v = Parents(DefId(i as u32), &mut facts.parents);
                visit_ref::block(&f.body.block, &mut v);
            }
        }
        let makers: FxHashSet<DefId> = (p.defs.iter())
            .filter_map(|d| match d {
                Def::Adt(a) => a.ctor,
                _ => None,
            })
            .collect();
        let mut made: FxHashSet<DefId> = FxHashSet::default();
        for (i, d) in p.defs.iter().enumerate() {
            if let Def::Fn(f) = d {
                if own(f) {
                    let maker = makers.contains(&DefId(i as u32));
                    let mut v = Writes {
                        p,
                        making: making(f),
                        this: maker
                            .then(|| f.params.get(f.captures.len()).map(|x| x.local))
                            .flatten(),
                        assigned: vec![],
                        changed: vec![],
                        fields: vec![],
                        made: &mut made,
                        globals: vec![],
                    };
                    visit_ref::block(&f.body.block, &mut v);
                    for l in v.assigned {
                        let root = facts.root(p, DefId(i as u32), l);
                        facts.assigned.insert(root);
                    }
                    facts.changed.extend(v.changed);
                    facts.globals.extend(v.globals);
                    for (d, name) in v.fields {
                        facts.written.entry(d).or_default().insert(name);
                    }
                }
            }
        }
        facts.spread_writes(p, &made);
        facts
    }

    /// A write through one type is one of all that may hold the same object.
    fn spread_writes(&mut self, p: &Program, made: &FxHashSet<DefId>) {
        // Written, says the check, in a way not seen here (by a computed key, by std).
        for d in p.assigned_objects.iter().chain(&p.freezable) {
            if !self.written.contains_key(d) && (!made.contains(d) || p.freezable.contains(d)) {
                self.written.entry(*d).or_default().insert(ANY.to_string());
            }
        }
        // Object types are structural, and a class's object is its base's too: by the field's
        // name, whatever the type is called.
        let mut names: FxHashSet<String> = FxHashSet::default();
        let mut by_shape: FxHashMap<Vec<&str>, FxHashSet<String>> = FxHashMap::default();
        for (d, fields) in &self.written {
            if let Def::Adt(a) = p.def(*d) {
                match a.kind {
                    AdtKind::Class => names.extend(fields.iter().cloned()),
                    _ => {
                        let shape = a.fields.iter().map(|f| f.name.as_str()).collect();
                        by_shape
                            .entry(shape)
                            .or_default()
                            .extend(fields.iter().cloned());
                    }
                }
            }
        }
        names.remove(ANY);
        for (i, def) in p.defs.iter().enumerate() {
            let Def::Adt(a) = def else { continue };
            let own: Vec<String> = match a.kind {
                AdtKind::Class if of_std(&a.name) => continue,
                AdtKind::Class => {
                    let has = |n: &&String| a.fields.iter().any(|f| f.name == **n);
                    names.iter().filter(has).cloned().collect()
                }
                _ => {
                    let shape: Vec<&str> = a.fields.iter().map(|f| f.name.as_str()).collect();
                    by_shape
                        .get(&shape)
                        .into_iter()
                        .flatten()
                        .cloned()
                        .collect()
                }
            };
            if !own.is_empty() {
                self.written.entry(DefId(i as u32)).or_default().extend(own);
            }
        }
    }

    /// Variable `l` of `d` as the function that declares it has it.
    fn root(&self, p: &Program, mut d: DefId, mut l: LocalId) -> (DefId, LocalId) {
        while let (Some(Def::Fn(f)), Some(&up)) = (p.defs.get(d.0 as usize), self.parents.get(&d)) {
            let Some(c) = f.captures.iter().find(|c| c.inner == l) else {
                break;
            };
            (d, l) = (up, c.outer);
        }
        (d, l)
    }

    /// Is the module's variable `d` assigned anywhere?
    pub fn is_written(&self, d: DefId) -> bool {
        self.globals.contains(&d)
    }

    pub fn is_assigned(&self, p: &Program, d: DefId, l: LocalId) -> bool {
        self.assigned.contains(&self.root(p, d, l))
    }

    /// May the contents of a `t` made elsewhere change in place? With `field`, that one's.
    pub fn may_change(&self, p: &Program, t: TyId, field: Option<&str>) -> bool {
        match p.types.kind(t) {
            TyKind::Adt(d, _) => {
                self.changed.contains(&t)
                    || self.written.get(d).is_some_and(|w| match field {
                        Some(f) => w.contains(f) || w.contains(ANY),
                        None => true,
                    })
            }
            TyKind::Option(x, _) | TyKind::Shared(x) => self.may_change(p, *x, field),
            TyKind::Array(_) | TyKind::Map(..) => self.changed.contains(&t),
            TyKind::Tuple(xs) => {
                self.changed.contains(&t) || xs.iter().any(|x| self.may_change(p, *x, None))
            }
            // Anything may stand behind these.
            TyKind::Dyn(..) | TyKind::Param(_) | TyKind::Op(..) => true,
            _ => false,
        }
    }
}

struct Parents<'a>(DefId, &'a mut FxHashMap<DefId, DefId>);

impl Visit for Parents<'_> {
    fn expr(&mut self, e: &Expr) {
        if let E::Closure(k) = e.kind {
            self.1.insert(k, self.0);
        }
    }
}

struct Writes<'a> {
    p: &'a Program,
    making: FxHashSet<LocalId>,
    /// `this`, in a constructor.
    this: Option<LocalId>,
    assigned: Vec<LocalId>,
    changed: Vec<TyId>,
    fields: Vec<(DefId, String)>,
    /// The types whose constructor assigns their fields.
    made: &'a mut FxHashSet<DefId>,
    globals: Vec<DefId>,
}

impl Writes<'_> {
    /// `base.<field> = …`.
    fn field(&mut self, base: &Expr, index: u32) {
        let TyKind::Adt(d, _) = self.p.types.kind(base.ty) else {
            return self.into(base);
        };
        let Def::Adt(a) = self.p.def(*d) else {
            return self.into(base);
        };
        let from = root_local(base);
        if from.is_some() && from == self.this && matches!(base.kind, E::Local(..)) {
            self.made.insert(*d);
            return;
        }
        if a.kind == AdtKind::Struct {
            self.assigned.extend(from);
        }
        if from.is_some_and(|l| self.making.contains(&l)) {
            self.made.insert(*d);
            return;
        }
        let name = a
            .fields
            .get(index as usize)
            .map_or(ANY, |f| f.name.as_str());
        self.fields.push((*d, name.to_string()));
    }

    fn into(&mut self, place: &Expr) {
        if root_local(place).is_some_and(|l| self.making.contains(&l)) {
            return;
        }
        self.changed.push(place.ty);
        // A value type lives in its variable: a change of a part is one of the variable.
        let by_value = match self.p.types.kind(place.ty) {
            TyKind::Adt(d, _) => {
                matches!(self.p.def(*d), Def::Adt(a) if a.kind == AdtKind::Struct)
            }
            TyKind::Array(_) | TyKind::Map(..) | TyKind::Dyn(..) => false,
            _ => true,
        };
        if by_value {
            self.assigned.extend(root_local(place));
        }
    }
}

impl Visit for Writes<'_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => match &place.kind {
                E::Local(l, _) => self.assigned.push(*l),
                E::Global(d) => {
                    self.globals.push(*d);
                }
                E::Field { base, index, .. } => self.field(base, *index),
                E::Index { base, .. } => self.into(base),
                _ => self.assigned.extend(root_local(place)),
            },
            E::Call { callee, args } => {
                // A function of the program says itself what it writes.
                let followed = matches!(callee, Callee::Def(d, _)
                    if matches!(self.p.def(*d), Def::Fn(f) if !of_std(&f.name) && f.generics == 0));
                for a in args.iter().filter(|a| changes(a)) {
                    if !followed {
                        self.into(a);
                    }
                }
                if let Callee::Indirect(f) = callee {
                    if changes(f) {
                        self.into(f);
                    }
                }
            }
            // Seen as another type (`any`, an interface), it may be written through that.
            E::ToDyn { expr, .. } => self.changed.push(expr.ty),
            _ => {}
        }
    }
}

/// The variables of `f` that hold a new array or object while `f` still makes it: every change of
/// it stands before anything else is done with it, so nobody ever sees one.
fn making(f: &FnDef) -> FxHashSet<LocalId> {
    #[derive(Default)]
    struct Uses {
        new: Vec<(LocalId, Span)>,
        writes: Vec<(LocalId, Span)>,
        /// The variables written by the calls and assignments being walked, to tell their reads.
        others: Vec<(LocalId, Span)>,
        written_at: FxHashSet<(LocalId, u32, u32)>,
        loops: Vec<Span>,
        captured: bool,
    }
    impl Visit for Uses {
        fn stmt(&mut self, s: &Stmt) {
            match &s.kind {
                S::Let {
                    local,
                    init: Some(x),
                } if matches!(x.kind, E::ArrayLit(_) | E::New { .. } | E::AdtLit { .. }) => {
                    self.new.push((*local, s.span));
                }
                S::While { .. } | S::ForOf { .. } => self.loops.push(s.span),
                _ => {}
            }
        }
        fn expr(&mut self, e: &Expr) {
            let mut write = |x: &Expr, at: Span| {
                if let (Some(l), E::Local(..)) = (root_local(x), &x.kind) {
                    self.writes.push((l, at));
                    self.written_at.insert((l, x.span.lo, x.span.hi));
                }
            };
            match &e.kind {
                E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                    if let E::Field { base, .. } | E::Index { base, .. } = &place.kind {
                        write(base, e.span);
                    }
                }
                E::Call { args, .. } => {
                    for a in args.iter().filter(|a| changes(a)) {
                        write(a, e.span);
                    }
                }
                E::Local(l, _) => self.others.push((*l, e.span)),
                E::Closure(_) => self.captured = true,
                _ => {}
            }
        }
    }
    let mut u = Uses::default();
    visit_ref::block(&f.body.block, &mut u);
    let within = |a: &Span, b: &Span| b.lo <= a.lo && a.hi <= b.hi;
    let mut out = FxHashSet::default();
    for (l, made) in &u.new {
        let writes: Vec<&Span> = u
            .writes
            .iter()
            .filter(|(x, _)| x == l)
            .map(|(_, s)| s)
            .collect();
        let mut others = u
            .others
            .iter()
            .filter(|(x, s)| x == l && !u.written_at.contains(&(*x, s.lo, s.hi)));
        // A function literal may have it too, by a number of its own.
        let captured = u.captured && !writes.is_empty();
        let early = others.any(|(_, s)| {
            writes.iter().any(|w| {
                s.lo < w.hi
                    || u.loops
                        .iter()
                        .any(|x| within(s, x) && within(w, x) && !within(made, x))
            })
        });
        if !writes.is_empty() && !captured && !early {
            out.insert(*l);
        }
    }
    out
}
