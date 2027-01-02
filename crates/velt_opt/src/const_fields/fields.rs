//! Constant fields of aggregate locals, and the pointer locals that alias them.
//!
//! A field of an aggregate local `a` is *constant* when every whole assignment of `a` is an
//! `Aggregate` rvalue with the same constant operand for that field and nothing else writes
//! the field. Taking `a`'s address is allowed only as `p = &a` into a single-definition
//! pointer local `p` that is read-only (see `readonly`): then no write can reach `a` through
//! memory, and reads `(*p as agg).f` see the constant too. Reads before `a`'s first
//! assignment would read uninitialized memory, which lowering never does.
//!
//! This is what closures need: a function value is `{ code, env }` built once, passed by
//! pointer, and called through `(*p).0`; knowing `code` lets constfold devirtualize the call.
//!
//! Fields that are aggregates themselves are known too when every definition copies the same
//! known aggregate local into them (`o = { true, closure }`, an optional function value):
//! reads along a field path (`o.1.0`, `(*p).1.0`) and pointers to a field (`p = &o.1`, the
//! narrowed payload of `f: F | null`) see the inner aggregate's constants.

use std::cell::OnceCell;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_vir::vir::{
    AggId, AggLayout, Const, FuncId, Function, Local, Operand, Place, Proj, Rvalue, Stmt,
    Terminator, Ty,
};

use super::readonly::ReadOnly;
use crate::locals::Usage;
use crate::visit::{derefs, stmt_operands_mut, term_operands_mut};

/// Known constant fields of an aggregate of type `agg`, sorted by field index.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Known {
    /// The aggregate type.
    pub agg: AggId,
    /// (field, value, field type).
    pub fields: Vec<(u32, Const, Ty)>,
    /// Aggregate fields with known fields of their own: (field, what is known about it).
    pub nested: Vec<(u32, Known)>,
}

impl Known {
    /// Whether some known field is a function address (worth specializing callees for).
    pub fn has_code(&self) -> bool {
        self.fields
            .iter()
            .any(|(_, c, _)| matches!(c, Const::Func(_)))
            || self.nested.iter().any(|(_, k)| k.has_code())
    }

    /// The functions whose addresses are known fields, at any depth.
    pub(super) fn codes(&self) -> Vec<FuncId> {
        let own = self.fields.iter().filter_map(|(_, c, _)| match c {
            Const::Func(f) => Some(*f),
            _ => None,
        });
        let inner = self.nested.iter().flat_map(|(_, k)| k.codes());
        own.chain(inner).collect()
    }

    fn nested_at(&self, field: u32) -> Option<&Known> {
        self.nested
            .iter()
            .find(|(f, _)| *f == field)
            .map(|(_, k)| k)
    }

    /// What is known about the aggregate at the end of the field path `path`.
    pub(super) fn at_path(&self, path: &[u32]) -> Option<&Known> {
        path.iter().try_fold(self, |k, &f| k.nested_at(f))
    }

    fn get(&self, field: u32) -> Option<(&Const, Ty)> {
        self.fields
            .iter()
            .find(|(f, _, _)| *f == field)
            .map(|(_, c, t)| (c, *t))
    }
}

/// Facts for one function: aggregate locals with constant fields, and pointer locals whose
/// pointee is such an aggregate.
#[derive(Default)]
pub(crate) struct Facts {
    /// Aggregate local → its constant fields.
    pub direct: FxHashMap<Local, Known>,
    /// Pointer local → constant fields of what it points to.
    pub pointers: FxHashMap<Local, Known>,
}

impl Facts {
    /// Nothing is known: there is nothing to rewrite, and no call to redirect.
    pub(crate) fn is_empty(&self) -> bool {
        self.direct.is_empty() && self.pointers.is_empty()
    }
}

/// A whole assignment of an aggregate local.
enum Def<'a> {
    /// `a = agg { ops }`.
    Aggregate(&'a [Operand]),
    /// `a = b` from another aggregate local.
    Copy(Local),
    /// Anything else (call result, copy from memory, …).
    Unknown,
}

/// Per-aggregate-local observations gathered in one scan.
#[derive(Default)]
struct Observed<'a> {
    /// Every whole assignment.
    defs: Vec<Def<'a>>,
    /// Fields written partially (`None` in the set: something unknown was written).
    dirty: Vec<Option<u32>>,
    /// Pointer locals assigned `&a` or `&a.f.g…` (with that field path); `None` for any
    /// other way the address was taken.
    pointers: Vec<Option<(Local, Vec<u32>)>>,
}

impl Observed<'_> {
    /// Whether fields may be known: every write is of a whole value or of a named field, and
    /// every whole value is an aggregate rvalue or a copy.
    fn may_know(&self) -> bool {
        !self.defs.is_empty()
            && !self.dirty.contains(&None)
            && !self.defs.iter().any(|d| matches!(d, Def::Unknown))
    }

    /// Whether some field is written with a constant.
    fn has_constant(&self) -> bool {
        self.defs.iter().any(|d| {
            matches!(d, Def::Aggregate(ops) if ops.iter().any(|o| matches!(o, Operand::Const(..))))
        })
    }
}

/// The aggregate locals of `func` whose fields may be known; empty unless a constant is written to one
/// (in most functions none is, and the usage scans of [`analyze`] are not made for them).
fn candidates(func: &Function) -> FxHashMap<Local, Observed<'_>> {
    let mut seen: FxHashMap<Local, Observed<'_>> = FxHashMap::default();
    for (i, l) in func.locals.iter().enumerate().skip(func.params.len()) {
        if matches!(l.ty, Ty::Agg(_)) {
            seen.insert(Local(i as u32), Observed::default());
        }
    }
    if seen.is_empty() {
        return seen;
    }
    for block in &func.blocks {
        for s in &block.stmts {
            observe_stmt(s, &mut seen);
        }
        if let Terminator::Call { dest: Some(d), .. } = &block.term {
            observe_write(d, None, &mut seen);
        }
    }
    // Locals whose fields are rewritten wholesale are unknown, and without a constant to start
    // from so is everything.
    seen.retain(|_, obs| obs.may_know());
    if !seen.values().any(|obs| obs.has_constant()) {
        seen.clear();
    }
    seen
}

/// Whether [`analyze`] may find something in `func`, whatever its callees do.
pub(crate) fn has_constant_fields(func: &Function) -> bool {
    !candidates(func).is_empty()
}

/// Analyze `func`.
pub(crate) fn analyze(aggs: &[AggLayout], func: &Function, ro: &ReadOnly) -> Facts {
    let mut seen = candidates(func);
    if seen.is_empty() {
        return Facts::default();
    }
    let usage = OnceCell::new();
    let usage = || usage.get_or_init(|| Usage::of(func));
    let read_only = read_only_pointers(func, ro, &seen);
    // So are those whose address escapes.
    let mut pointers: FxHashMap<Local, Vec<(Local, Vec<u32>)>> = FxHashMap::default();
    seen.retain(
        |&a, obs| match safe_pointers(func, usage, &read_only, obs) {
            Some(ps) => {
                pointers.insert(a, ps);
                true
            }
            None => false,
        },
    );
    let known = solve(aggs, func, &seen);
    let mut facts = Facts::default();
    for (a, k) in known {
        for (p, path) in &pointers[&a] {
            if let Some(inner) = k.at_path(path) {
                facts.pointers.insert(*p, inner.clone());
            }
        }
        facts.direct.insert(a, k);
    }
    facts
}

/// Constant fields of every candidate, following copies between candidates: a local is
/// decided once all the locals it copies from are, so copy chains resolve in order (cycles
/// stay undecided, i.e. unknown). Kahn's algorithm over the copy edges, so long copy chains
/// cost one visit per local instead of one pass over all candidates per link.
fn solve(
    aggs: &[AggLayout],
    func: &Function,
    seen: &FxHashMap<Local, Observed>,
) -> FxHashMap<Local, Known> {
    let mut pending: FxHashMap<Local, usize> = FxHashMap::default();
    let mut dependents: FxHashMap<Local, Vec<Local>> = FxHashMap::default();
    for (&a, obs) in seen {
        // Copies of candidates, whole or into a field of an aggregate rvalue; each counted
        // once. A local copied into itself depends on nothing it does not already know.
        let deps: FxHashSet<Local> = obs
            .defs
            .iter()
            .flat_map(|d| match d {
                Def::Copy(b) => vec![*b],
                Def::Aggregate(ops) => ops.iter().filter_map(copied_local).collect(),
                Def::Unknown => vec![],
            })
            .filter(|b| seen.contains_key(b))
            .collect();
        let mut count = 0;
        for b in deps {
            dependents.entry(b).or_default().push(a);
            count += 1;
        }
        pending.insert(a, count);
    }
    let mut ready: Vec<Local> = pending
        .iter()
        .filter_map(|(&a, &c)| (c == 0).then_some(a))
        .collect();
    let mut decided: FxHashMap<Local, Option<Known>> = FxHashMap::default();
    while let Some(a) = ready.pop() {
        let Ty::Agg(id) = func.locals[a.0 as usize].ty else {
            continue;
        };
        let known = aggs
            .get(id.0 as usize)
            .and_then(|layout| constant_fields(id, layout, &seen[&a], &decided));
        decided.insert(a, known);
        for d in dependents.get(&a).into_iter().flatten() {
            let c = pending.get_mut(d).expect("ICE: dependent is a candidate");
            *c -= 1;
            if *c == 0 {
                ready.push(*d);
            }
        }
    }
    decided
        .into_iter()
        .filter_map(|(a, k)| k.map(|k| (a, k)))
        .collect()
}

fn observe_stmt<'a>(s: &'a Stmt, seen: &mut FxHashMap<Local, Observed<'a>>) {
    let Stmt::Assign(dst, rv) = s else { return };
    if let Rvalue::AddrOf(q) = rv {
        if let Some(obs) = seen.get_mut(&q.local) {
            if !derefs(q) {
                let path: Option<Vec<u32>> = q
                    .proj
                    .iter()
                    .map(|p| match p {
                        Proj::Field(f) => Some(*f),
                        _ => None,
                    })
                    .collect();
                let path = path.filter(|_| dst.proj.is_empty());
                obs.pointers.push(path.map(|path| (dst.local, path)));
            }
        }
    }
    observe_write(dst, Some(rv), seen);
}

/// Record a write of `dst` (with `rv` for assignments, `None` for call results).
fn observe_write<'a>(
    dst: &Place,
    rv: Option<&'a Rvalue>,
    seen: &mut FxHashMap<Local, Observed<'a>>,
) {
    let Some(obs) = seen.get_mut(&dst.local) else {
        return;
    };
    if derefs(dst) {
        // Writes memory reached through a pointer stored in the aggregate, not the aggregate.
        return;
    }
    match (dst.proj.first(), rv) {
        (None, Some(Rvalue::Aggregate(_, ops))) => obs.defs.push(Def::Aggregate(ops)),
        (None, Some(Rvalue::Use(Operand::Copy(src)))) if src.proj.is_empty() => {
            obs.defs.push(Def::Copy(src.local))
        }
        (None, _) => obs.defs.push(Def::Unknown),
        (Some(Proj::Field(f)), _) => obs.dirty.push(Some(*f)),
        (Some(_), _) => obs.dirty.push(None),
    }
}

/// The locals holding some candidate's address that are only read through (one scan for all).
fn read_only_pointers(
    func: &Function,
    ro: &ReadOnly,
    seen: &FxHashMap<Local, Observed>,
) -> FxHashSet<Local> {
    let candidates: Vec<Local> = seen
        .values()
        .flat_map(|obs| obs.pointers.iter().flatten().map(|(p, _)| *p))
        .collect::<FxHashSet<_>>()
        .into_iter()
        .collect();
    if candidates.is_empty() {
        return FxHashSet::default();
    }
    let verdicts = ro.read_only_locals(func, &candidates, true);
    candidates
        .into_iter()
        .zip(verdicts)
        .filter_map(|(p, ok)| ok.then_some(p))
        .collect()
}

/// The pointer locals holding the aggregate's address, if every one of them is safe.
fn safe_pointers<'u>(
    func: &Function,
    usage: impl Fn() -> &'u Usage,
    read_only: &FxHashSet<Local>,
    obs: &Observed,
) -> Option<Vec<(Local, Vec<u32>)>> {
    let mut out = Vec::with_capacity(obs.pointers.len());
    for p in &obs.pointers {
        let (p, path) = p.clone()?;
        let single = usage().is_register(p) && usage().get(p).defs == 1;
        let is_param = (p.0 as usize) < func.params.len();
        if !single || is_param || !read_only.contains(&p) {
            return None;
        }
        out.push((p, path));
    }
    Some(out)
}

/// What a definition stores into a field, when it is known.
#[derive(Clone, PartialEq)]
enum FieldValue {
    Scalar(Const, Ty),
    Agg(Known),
}

/// The local an operand copies whole, if any.
fn copied_local(op: &Operand) -> Option<Local> {
    match op {
        Operand::Copy(p) if p.proj.is_empty() => Some(p.local),
        _ => None,
    }
}

/// What a definition stores into field `f`, if it is known.
fn def_field(
    def: &Def,
    f: u32,
    decided: &FxHashMap<Local, Option<Known>>,
    id: AggId,
) -> Option<FieldValue> {
    match def {
        Def::Aggregate(ops) => match ops.get(f as usize)? {
            Operand::Const(c, t) => Some(FieldValue::Scalar(c.clone(), *t)),
            op => {
                let known = decided.get(&copied_local(op)?)?.as_ref()?;
                Some(FieldValue::Agg(known.clone()))
            }
        },
        Def::Copy(b) => {
            let known = decided.get(b)?.as_ref()?;
            if known.agg != id {
                return None;
            }
            match known.get(f) {
                Some((c, t)) => Some(FieldValue::Scalar(c.clone(), t)),
                None => known.nested_at(f).cloned().map(FieldValue::Agg),
            }
        }
        Def::Unknown => None,
    }
}

fn constant_fields(
    id: AggId,
    layout: &AggLayout,
    obs: &Observed,
    decided: &FxHashMap<Local, Option<Known>>,
) -> Option<Known> {
    let arity_ok = obs.defs.iter().all(|d| match d {
        Def::Aggregate(ops) => ops.len() == layout.fields.len(),
        Def::Copy(_) => true,
        Def::Unknown => false,
    });
    if !arity_ok {
        return None;
    }
    let (mut fields, mut nested) = (Vec::new(), Vec::new());
    for (f, &(ty, _)) in layout.fields.iter().enumerate() {
        let f = f as u32;
        if obs.dirty.contains(&Some(f)) {
            continue;
        }
        let Some(v) = def_field(&obs.defs[0], f, decided, id) else {
            continue;
        };
        let same = obs.defs[1..]
            .iter()
            .all(|d| def_field(d, f, decided, id).as_ref() == Some(&v));
        match v {
            FieldValue::Scalar(c, t) if same && ty.is_scalar() && t == ty => {
                fields.push((f, c, ty))
            }
            FieldValue::Agg(k) if same && ty == Ty::Agg(k.agg) => nested.push((f, k)),
            _ => {}
        }
    }
    (!fields.is_empty() || !nested.is_empty()).then_some(Known {
        agg: id,
        fields,
        nested,
    })
}

/// Replace reads of known fields by their constants; returns whether anything changed.
pub(crate) fn rewrite(func: &mut Function, facts: &Facts) -> bool {
    if facts.is_empty() {
        return false;
    }
    let mut changed = false;
    let mut replace = |op: &mut Operand| {
        if let Some((c, ty)) = known_read(op, facts) {
            *op = Operand::Const(c, ty);
            changed = true;
        }
    };
    for block in &mut func.blocks {
        for s in &mut block.stmts {
            stmt_operands_mut(s, &mut replace);
        }
        term_operands_mut(&mut block.term, &mut replace);
    }
    changed
}

/// The constant an operand reads, if it reads a known field.
fn known_read(op: &Operand, facts: &Facts) -> Option<(Const, Ty)> {
    let Operand::Copy(place) = op else {
        return None;
    };
    let (known, path) = match place.proj.as_slice() {
        [Proj::Deref(Ty::Agg(id)), path @ ..] => {
            let known = facts.pointers.get(&place.local)?;
            if known.agg != *id {
                return None;
            }
            (known, path)
        }
        path => (facts.direct.get(&place.local)?, path),
    };
    // A field path `.f`, `.f.g`, ..., through known aggregate fields to a scalar one.
    let (Proj::Field(field), outer) = path.split_last()? else {
        return None;
    };
    let mut known = known;
    for p in outer {
        let Proj::Field(f) = p else { return None };
        known = known.nested_at(*f)?;
    }
    known.get(*field).map(|(c, t)| (c.clone(), t))
}
