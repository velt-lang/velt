//! A spelling of a type that is the same in every program (#2943 phase 1, "Stable identity" in
//! docs/internals/design/build-architecture.md): by structure and by qualified name, never by
//! `TyId`, `DefId`, alias name or load order. Unions order their members by it
//! (`crate::unions`), so a union std writes has the same variants, in the same order, in every
//! program; before, members were ordered by interned id, which depends on what the program
//! interned first.
//!
//! Two types with the same spelling are the same type except for two named types with the same
//! qualified name (which modules can't declare) and a type that reaches itself through a union
//! (`type Json = … | Json[]`), spelled `^` inside itself. Unions tie-break on the interned id in
//! those cases only.
//!
//! A type is written in another in full up to [`LONG`] bytes: of a longer one its start and a
//! hash, and it is spelled once, or types that mention each other several times would double the
//! text at each step (#5605, #5657). One that reaches a union around it is spelled for its place
//! only, and union aliases that name each other have no other parts (#5837): a type of more than
//! [`FULL`] parts, counted as if all were written in full, is spelled with the number of the first
//! mention where a part of it is met again.

use std::collections::hash_map::Entry;
use std::rc::Rc;

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{DefId, FloatTy, IntTy, LitValue, Nothing, TyId, TyKind, TyOp};

/// The longest spelling of a part written in full, in bytes.
const LONG: usize = 200;

/// The most parts a type has whose parts are each spelled where they are mentioned.
const FULL: u32 = 2_000;

/// The unions being spelled, so one that reaches itself is `^` inside itself.
#[derive(Default)]
struct Around {
    unions: Vec<DefId>,
    /// The outermost of them that a `^` written since this was reset stands for.
    reached: Option<usize>,
    /// A union without its members yet was met (an alias still being resolved): what holds it is
    /// spelled again later.
    unfinished: bool,
    /// The parts met so far. One spelled before counts as many as it has, so the spelling
    /// doesn't depend on what was spelled first.
    parts: u32,
    /// For a name ([`Ctx::canon_iface_digest`]): interfaces named by their text are spelled by their
    /// members, deferred forms as they are written, and what a function type of a site throws is
    /// left out. Nothing of it is remembered.
    names: bool,
    /// The interfaces being spelled so, so one that reaches itself is its place in them.
    ifaces: Vec<DefId>,
    /// The deferred forms written so far (`Ctx::op_written`).
    ops: FxHashMap<TyOp, Option<u128>>,
    /// The parts of several parts met so far, by the order they came in, when one met again is
    /// written as its number.
    met: Option<FxHashMap<TyId, usize>>,
}

impl Around {
    /// Has the type too many parts, so what is written of it is not used?
    fn too_long(&self) -> bool {
        self.met.is_none() && self.parts > FULL
    }
}

impl Ctx<'_> {
    /// `t` spelled the same in every program (module docs). Types don't change once interned,
    /// so each is spelled once (`Ctx::canon_keys`).
    pub(crate) fn canon_key(&mut self, t: TyId) -> Rc<str> {
        if let Some(k) = self.canon_keys.get(&t) {
            return k.clone();
        }
        let mut out = String::new();
        let mut around = Around::default();
        self.canon_into(t, &mut out, &mut around);
        let mut work = around.parts.min(FULL);
        if around.too_long() {
            out.clear();
            let mut around = Around {
                met: Some(FxHashMap::default()),
                ..Around::default()
            };
            self.canon_into(t, &mut out, &mut around);
            work += around.parts;
        }
        crate::check_work::add_type_spelling(work.into());
        let k: Rc<str> = out.into();
        self.canon_keys.insert(t, k.clone());
        k
    }

    /// A digest of `t`'s spelling ([`Self::canon_key`]): two types with the same one are the same
    /// type but where the spelling can't tell them apart (module docs). Nothing is remembered of
    /// `t` itself, which may hold a union that has no members yet.
    pub(crate) fn canon_digest(&self, t: TyId) -> u64 {
        self.digest(false, |out, around| self.canon_into(t, out, around))
    }

    /// A digest of all that makes interface `d`, which is named by its text, the one it is: its
    /// members over its own type parameters, with what those of a generic method extend. The same in
    /// every program (`crate::iface_names`).
    pub(crate) fn canon_iface_digest(&self, d: DefId) -> u64 {
        self.digest(true, |out, around| self.canon_members(d, out, around))
    }

    fn digest(&self, names: bool, write: impl Fn(&mut String, &mut Around)) -> u64 {
        let mut out = String::new();
        let mut around = Around {
            names,
            ..Around::default()
        };
        write(&mut out, &mut around);
        if around.too_long() {
            out.clear();
            let mut around = Around {
                names,
                met: Some(FxHashMap::default()),
                ..Around::default()
            };
            write(&mut out, &mut around);
        }
        fnv128(&out) as u64
    }

    /// Appends the spelling of `t` as a part of another type: a long one is shortened.
    fn canon_into(&self, t: TyId, out: &mut String, around: &mut Around) {
        around.parts = around.parts.saturating_add(1);
        if around.too_long() {
            return;
        }
        let structural = match self.ty.kind(t) {
            TyKind::Adt(d, _) => match self.info.get(d.0 as usize) {
                Some(DefInfo::Adt(a)) => a.kind == crate::hir::AdtKind::Anon,
                Some(DefInfo::Enum(e)) => e.is_union,
                _ => false,
            },
            TyKind::Tuple(_)
            | TyKind::FnPtr { .. }
            | TyKind::Map(..)
            | TyKind::Result(..)
            | TyKind::Promise(..)
            | TyKind::Dyn(..)
            | TyKind::Op(..) => false,
            // One part at most, which is short itself.
            _ => return self.canon_whole(t, out, around),
        };
        if let Some(met) = &mut around.met {
            let next = met.len();
            match met.entry(t) {
                Entry::Occupied(n) => return out.push_str(&format!("~{}", n.get())),
                Entry::Vacant(v) => v.insert(next),
            };
            return self.canon_whole(t, out, around);
        }
        if around.names {
            return self.canon_whole(t, out, around);
        }
        if let Some((k, parts)) = self.canon_parts.borrow().get(&t) {
            around.parts = around.parts.saturating_add(*parts);
            return out.push_str(k);
        }
        let before = around.parts;
        let outer = around.reached.take();
        let at = out.len();
        self.canon_whole(t, out, around);
        // One with a `^` for a union around it is spelled for this place only.
        let open = around.reached.filter(|&at| at < around.unions.len());
        around.reached = match (outer, open) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if open.is_some() || around.unfinished || around.too_long() {
            return;
        }
        let long = out.len() - at > LONG;
        if long {
            let hash = fnv128(&out[at..]);
            let end = (at..=at + LONG).rev().find(|&i| out.is_char_boundary(i));
            out.truncate(end.unwrap_or(at));
            out.push_str(&format!("#{hash:032x}"));
        }
        // A short one is as quickly spelled again, but for an object type's or a union's lookups.
        if long || structural {
            let part = (out[at..].into(), around.parts - before);
            self.canon_parts.borrow_mut().insert(t, part);
        }
    }

    fn canon_whole(&self, t: TyId, out: &mut String, around: &mut Around) {
        let list = |s: &Self, ts: &[TyId], out: &mut String, around: &mut Around| {
            out.push('<');
            for (i, t) in ts.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                s.canon_into(*t, out, around);
            }
            out.push('>');
        };
        match self.ty.kind(t) {
            // The built-in types first (`!` sorts before every other spelling), in the order
            // `Types::new` makes them, so a union of them reads as it always has: `boolean |
            // string | f64`, `string | i64` (TypeScript also shows `string | number`).
            TyKind::Int(i) => out.push_str(&format!("!{:02}", int_rank(*i))),
            TyKind::Float(f) => out.push_str(&format!("!{:02}", float_rank(*f))),
            TyKind::Bool => out.push_str("!03"),
            TyKind::Str => out.push_str("!04"),
            TyKind::Unit => out.push_str("!00"),
            TyKind::Never => out.push_str("!01"),
            TyKind::Error => out.push_str("!02"),
            TyKind::Symbol => out.push_str("symbol"),
            TyKind::Ptr(p) => {
                out.push('*');
                self.canon_into(*p, out, around);
            }
            TyKind::Simd(s) => out.push_str(s.name()),
            TyKind::Param(i) => out.push_str(&format!("${i}")),
            TyKind::Literal(v) => match v {
                LitValue::Str(s) => out.push_str(&format!("{s:?}")),
                LitValue::Int(i, n) => out.push_str(&format!("{n}{i:?}")),
                LitValue::Float(f, bits) => out.push_str(&format!("{bits:x}{f:?}")),
                LitValue::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            },
            TyKind::Array(e) => {
                out.push_str("[]");
                self.canon_into(*e, out, around);
            }
            TyKind::Map(k, v) => {
                out.push_str("Map");
                list(self, &[*k, *v], out, around);
            }
            TyKind::Tuple(ts) => {
                out.push_str("tuple");
                list(self, ts, out, around);
            }
            TyKind::Option(t, n) => {
                out.push_str(match n {
                    Nothing::Null => "null|",
                    Nothing::Undefined => "undefined|",
                    Nothing::Both => "null|undefined|",
                });
                self.canon_into(*t, out, around);
            }
            TyKind::Result(a, b) => {
                out.push_str("Result");
                list(self, &[*a, *b], out, around);
            }
            TyKind::Promise(a, b) => {
                out.push_str("Promise");
                list(self, &[*a, *b], out, around);
            }
            TyKind::Shared(t) => {
                out.push_str("shared");
                list(self, &[*t], out, around);
            }
            TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            } => {
                out.push_str(if *rest { "fn..." } else { "fn" });
                list(self, params, out, around);
                list(self, &[*ret, *throws], out, around);
            }
            TyKind::Closure(d) => {
                out.push_str("closure ");
                out.push_str(&self.canon_def_name(*d));
            }
            TyKind::Dyn(d, args) => {
                out.push_str("dyn ");
                match around.names && crate::iface_names::is_text(&self.canon_def_name(*d)) {
                    true => self.canon_members(*d, out, around),
                    false => out.push_str(&self.canon_def_name(*d)),
                }
                list(self, args, out, around);
            }
            TyKind::Op(op, args) => {
                match op {
                    // What it throws is no part of the type (`throws::vars`).
                    TyOp::ErrSite(_) if around.names => return out.push_str("!01"),
                    _ => match around.names.then(|| self.op_named(*op, around)).flatten() {
                        Some(written) => out.push_str(&format!("op {written:032x}")),
                        None => out.push_str(&format!("op {op:?}")),
                    },
                }
                list(self, args, out, around);
            }
            TyKind::Adt(d, args) => self.canon_adt(*d, args, out, around),
        }
    }

    fn op_named(&self, op: TyOp, around: &mut Around) -> Option<u128> {
        *around.ops.entry(op).or_insert_with(|| self.op_written(op))
    }

    /// The members of interface `d`: see [`Self::canon_iface_digest`].
    fn canon_members(&self, d: DefId, out: &mut String, around: &mut Around) {
        if let Some(at) = around.ifaces.iter().position(|&i| i == d) {
            return out.push_str(&format!("^{at}"));
        }
        let Some(i) = self.iface(d) else {
            return;
        };
        around.ifaces.push(d);
        out.push_str(&format!("iface {}{{", i.generics.len()));
        for f in &i.fields {
            out.push_str(&format!("{:?}{}:", f.name, u8::from(f.optional)));
            self.canon_into(f.ty, out, around);
            out.push(';');
        }
        for m in &i.methods {
            let flags = [m.is_getter, m.mut_this, m.rest].map(u8::from);
            out.push_str(&format!("{:?}{flags:?}(", m.name));
            for p in &m.params {
                self.canon_into(p.ty, out, around);
                out.push(',');
            }
            out.push(')');
            self.canon_into(m.ret, out, around);
            for (k, bounds) in m.generics.bounds.iter().enumerate() {
                out.push_str(" own");
                for b in bounds {
                    out.push(':');
                    let t = self.canon_def_name(b.iface);
                    match crate::iface_names::is_text(&t) {
                        true => self.canon_members(b.iface, out, around),
                        false => out.push_str(&t),
                    }
                    for a in &b.args {
                        out.push(',');
                        self.canon_into(*a, out, around);
                    }
                }
                if let Some(t) = m.generics.constraints.get(k).copied().flatten() {
                    out.push_str(" extends ");
                    self.canon_into(t, out, around);
                }
            }
            out.push(';');
        }
        if let Some(t) = self.generic_fn_rest_form(d) {
            out.push_str("rest ");
            self.canon_into(t, out, around);
        }
        out.push('}');
        around.ifaces.pop();
    }

    fn canon_adt(&self, d: DefId, args: &[TyId], out: &mut String, around: &mut Around) {
        match self.info.get(d.0 as usize) {
            // A union is its members, in canonical order: `A | B` is `B | A`.
            Some(DefInfo::Enum(e)) if e.is_union => {
                if let Some(at) = around.unions.iter().position(|&u| u == d) {
                    out.push('^');
                    around.reached = Some(around.reached.map_or(at, |r| r.min(at)));
                    return;
                }
                around.unfinished |= e.variants.is_empty();
                around.unions.push(d);
                let mut members: Vec<String> = (e.variants.iter())
                    .map(|v| {
                        let mut s = String::new();
                        self.canon_into(v.payload[0], &mut s, around);
                        s
                    })
                    .collect();
                around.unions.pop();
                members.sort();
                out.push('(');
                out.push_str(&members.join("|"));
                out.push(')');
            }
            // An anonymous object type is its fields, in order.
            Some(DefInfo::Adt(a)) if a.kind == crate::hir::AdtKind::Anon => {
                out.push('{');
                for f in &a.fields {
                    // Quoted, so a name holding `:` or `;` can't read as two fields.
                    out.push_str(&format!("{:?}", f.name));
                    out.push(':');
                    self.canon_into(f.ty, out, around);
                    out.push(';');
                }
                out.push('}');
            }
            _ => out.push_str(&self.canon_def_name(d)),
        }
        if !args.is_empty() {
            out.push('<');
            for (i, t) in args.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                self.canon_into(*t, out, around);
            }
            out.push('>');
        }
    }

    /// A definition's qualified name, which modules make unique.
    fn canon_def_name(&self, d: DefId) -> String {
        match self.info.get(d.0 as usize) {
            Some(DefInfo::Adt(a)) => a.qual_name.clone(),
            Some(DefInfo::Enum(e)) => e.qual_name.clone(),
            Some(DefInfo::Iface(i)) => i.qual_name.clone(),
            Some(DefInfo::Fn(f)) => f.name.clone(),
            Some(DefInfo::Global(g)) => g.qual_name.clone(),
            // Not a definition sema made (an internal error elsewhere): no name to spell.
            None => "?".to_string(),
        }
    }
}

/// Where an integer type sorts among the built-in types (`Ctx::canon_into`): `i32`, `i64`, `u64`
/// and `usize` as `Types::new` makes them, the others after every built-in.
fn int_rank(i: IntTy) -> u32 {
    match i {
        IntTy::I32 => 5,
        IntTy::I64 => 6,
        IntTy::U64 => 7,
        IntTy::USize => 8,
        IntTy::I8 => 20,
        IntTy::I16 => 21,
        IntTy::ISize => 22,
        IntTy::U8 => 23,
        IntTy::U16 => 24,
        IntTy::U32 => 25,
    }
}

/// [`int_rank`] for float types: `f64` with the built-ins.
fn float_rank(f: FloatTy) -> u32 {
    match f {
        FloatTy::F64 => 9,
        FloatTy::F32 => 30,
        FloatTy::F16 => 31,
        FloatTy::BF16 => 32,
    }
}

/// The 128-bit FNV-1a hash of `s`: the same on every machine.
pub(crate) fn fnv128(s: &str) -> u128 {
    s.bytes()
        .fold(0x6c62_272e_07bb_0142_62b8_2175_6295_c58d, |h, b| {
            (h ^ u128::from(b)).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b)
        })
}
