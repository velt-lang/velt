//! What each named definition of a program says about the values that outlive an edit, for
//! `velt dev` ([`super::CountedSeed::representation_change`], docs/internals/design/hot-reload.md
//! "Which edits hot-swap"): the fields of a class, `struct` or interface with their types, in
//! order; an interface's methods; an enum's members; a function's signature and captures; the type
//! of a module-level `let`. Two versions' code may meet the same values only where these agree.
//! The compiled layouts don't tell: an object is a pointer whatever its class, an array three words
//! whatever its elements (#5220).
//!
//! Types are spelled as symbols spell them (`Cx::type_key`): a named type by its name, whose own
//! entry is compared, and an object type or a union written out, which is another type once a
//! member of it changes. A name missing from one version may still have been in an earlier
//! one. The host compares a returning name with the record kept when it went away.

use rustc_hash::FxHashMap;
use velt_sema::hir::{AdtKind, Def, DefId, FieldDef, FnDef, PassMode};

use crate::lower::Cx;

/// A definition's parts in order: a name and what is said of it.
pub(super) type Shape = Vec<(String, String)>;

/// A pointer looks the same whether the caller or the callee keeps the argument.
/// Record the final modes used by call.rs and abi.rs, including the receiver. A
/// result belongs to the caller by its type. The VIR passes don't change this ABI.
/// An empty string stands for all Copy. Its arity is in the signature.
/// Keep the key even for that case: a missing key means no code yet.
/// `lent`: which params it keeps and is lent all the same (param_attrs/lent.rs).
fn ownership(f: &FnDef, lent: u64) -> Box<str> {
    if f.params.iter().all(|p| matches!(p.mode, PassMode::Copy)) {
        return Box::default();
    }
    f.params
        .iter()
        .enumerate()
        .map(|(i, p)| match i < 64 && lent >> i & 1 == 1 {
            true => passing(PassMode::Borrow),
            false => passing(p.mode),
        })
        .collect::<String>()
        .into_boxed_str()
}

fn passing(mode: PassMode) -> char {
    match mode {
        PassMode::Owned => 'o',
        PassMode::Copy => 'c',
        PassMode::Borrow | PassMode::BorrowMut => 'b',
    }
}

/// The shapes of a program's named definitions, by kind and qualified name. One name may be
/// several definitions' (the hidden structs of object literals, overloads).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::lower) struct Shapes(
    pub(super) FxHashMap<String, Vec<Shape>>,
    // Exactly one list per emitted symbol. No nested vectors or second
    // copy of the function's name, even on a large program's first start.
    pub(super) FxHashMap<Box<str>, Box<str>>,
);

impl Shapes {
    /// How a definition both versions have changed, as a restart's reason; the first by name.
    pub(super) fn change(&self, next: &Shapes) -> Option<String> {
        let mut changed: Vec<(&String, &Shape, &Shape)> = (self.0.iter())
            .filter_map(|(name, before)| {
                let after = next.0.get(name)?;
                let lost = before.iter().find(|s| !after.contains(s))?;
                let gained = after.iter().find(|s| !before.contains(s))?;
                Some((name, lost, gained))
            })
            .collect();
        changed.sort_by_key(|(name, ..)| *name);
        if let Some((name, before, after)) = changed.first() {
            return Some(describe(name, before, after));
        }
        let changed = self
            .1
            .iter()
            .filter_map(|(key, modes)| (next.1.get(key)? != modes).then_some(key))
            .min()?;
        Some(format!(
            "the signature of {} changed",
            crate::mangle::demangle(changed)
        ))
    }
}

/// `the type of H.p changed`, `H gained a field`, … for the definition `name` (`adt H`).
fn describe(name: &str, before: &Shape, after: &Shape) -> String {
    let (kind, full) = name.split_once(' ').unwrap_or(("", name));
    match kind {
        "fn" => return format!("the signature of {full} changed"),
        "captures" => return format!("the captures of {full} changed"),
        "let" => return "the type of a module state slot changed".to_string(),
        "enum" => return format!("the members of {full} changed"),
        _ => {}
    }
    let names = |s: &Shape| s.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    if names(before) == names(after) {
        let part = (before.iter().zip(after)).find(|(a, b)| a != b);
        let part = part.map_or("", |((n, _), _)| n.as_str());
        return format!("the type of {full}.{part} changed");
    }
    match after.len().cmp(&before.len()) {
        std::cmp::Ordering::Greater => format!("{full} gained a field"),
        std::cmp::Ordering::Less => format!("{full} lost a field"),
        std::cmp::Ordering::Equal if kind == "iface" => format!("the members of {full} changed"),
        std::cmp::Ordering::Equal => format!("the fields of {full} changed"),
    }
}

impl Cx<'_> {
    /// The shapes of the program's definitions.
    pub(super) fn shapes(&self) -> Shapes {
        let mut out: FxHashMap<String, Vec<Shape>> = FxHashMap::default();
        for i in 0..self.hir.all_defs(crate::lower::record::between()).len() {
            let d = DefId(i as u32);
            if self.is_left_over(d) || !self.is_used(d) {
                continue;
            }
            for (name, shape) in self.shapes_of(self.hir.def(d)) {
                out.entry(name).or_default().push(shape);
            }
        }
        let mut shapes = Shapes(out, FxHashMap::default());
        self.passing_shapes(None, |key, shape| {
            shapes.1.insert(key.into(), shape);
        });
        shapes
    }

    /// Only a lowered body has callers compiled to its passing convention.
    /// Before it is needed, a declaration can have provisional modes. Use
    /// the emitted symbol, including the instance and any calling adapter.
    pub(super) fn passing_shapes(
        &self,
        built: Option<&rustc_hash::FxHashSet<usize>>,
        mut record: impl FnMut(&str, Box<str>),
    ) {
        for (work, id) in &self.work_map {
            let i = id.0 as usize;
            if built.is_some_and(|ids| !ids.contains(&i)) {
                continue;
            }
            let Some(d) = crate::lower::work_defs::work_def(work) else {
                continue;
            };
            if let (Def::Fn(f), Some(code)) = (self.hir.def(d), self.funcs[i].as_ref()) {
                let lent = self.lent_params.get(&d).copied().unwrap_or_default();
                record(&code.symbol, ownership(f, lent));
            }
        }
    }

    pub(super) fn shapes_of(&self, def: &Def) -> Vec<(String, Shape)> {
        match def {
            // An object type is spelled out where it is used.
            Def::Adt(a) if a.kind == AdtKind::Anon => vec![],
            Def::Adt(a) => {
                let mut shape = self.field_shapes(&a.fields);
                shape.extend(a.base.map(|b| ("extends".to_string(), self.type_key(b))));
                // The slots of its table, in order.
                shape.extend((a.vtable.iter()).map(|&m| (self.def_name(m), String::new())));
                vec![(format!("adt {}", a.name), shape)]
            }
            Def::Interface(f) => {
                let mut shape = self.field_shapes(&f.fields);
                shape.extend((f.methods.iter()).map(|m| (m.name.clone(), String::new())));
                vec![(format!("iface {}", f.name), shape)]
            }
            Def::Enum(e) if !e.is_union => {
                let member = |v: &velt_sema::hir::VariantDef| {
                    let payload: Vec<String> =
                        v.payload.iter().map(|t| self.type_key(*t)).collect();
                    let value = v.str_value.as_deref().unwrap_or_default();
                    let said = format!("{} {value:?} {}", v.discriminant, payload.join(", "));
                    (v.name.clone(), said)
                };
                vec![(
                    format!("enum {}", e.name),
                    e.variants.iter().map(member).collect(),
                )]
            }
            Def::Fn(f) => {
                let params: Vec<String> = f.params.iter().map(|p| self.type_key(p.ty)).collect();
                // With one error type for all it tells nothing: whether a function throws is in its
                // compiled signature. (A closure the edit removed, whose definition a warm check
                // leaves, has none.)
                let own = (f.throws).filter(|_| self.hir.types().one_error.is_none());
                let throws = own.map(|t| self.type_key(t)).unwrap_or_default();
                let ret = self.type_key(f.ret);
                let sig = format!("({}) => {ret} throws {throws}", params.join(", "));
                let mut out = vec![(format!("fn {}", f.name), vec![(String::new(), sig)])];
                if !f.captures.is_empty() {
                    let local = |c: &velt_sema::hir::Capture| {
                        let l = f.body.locals.get(c.inner.0 as usize)?;
                        // The environment uses the capture's own mode, including in an async body.
                        let ty = self.type_key(l.ty);
                        let how = (passing(c.mode), c.counted, l.boxed, f.shares_captures);
                        Some((l.name.clone(), format!("{how:?} {ty}")))
                    };
                    let captures = f.captures.iter().filter_map(local).collect();
                    out.push((format!("captures {}", f.name), captures));
                }
                out
            }
            Def::Global(g) if g.is_slot => {
                let shape = vec![(String::new(), self.type_key(g.ty))];
                vec![(format!("let {}", g.name), shape)]
            }
            _ => vec![],
        }
    }

    fn field_shapes(&self, fields: &[FieldDef]) -> Shape {
        let said = |f: &FieldDef| {
            let how = [f.optional, f.presence, f.cell, f.weak].map(|b| if b { '1' } else { '0' });
            let how: String = how.iter().collect();
            (f.name.clone(), format!("{} {how}", self.type_key(f.ty)))
        };
        fields.iter().map(said).collect()
    }
}
