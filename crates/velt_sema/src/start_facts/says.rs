//! What a checked body says to the rest of the program (#7066), in order.
//!
//! The passes over the whole program come to their facts by what bodies do with objects, functions,
//! `any`s and errors. An expression made of plain values alone (numbers, texts, booleans; no call,
//! no object) says nothing to them, nor does a statement of such: `n * 2 + 1` may become another. But
//! a text does that could be a name ([`telling_nothing`]).
//! Everything else counts, in order: what it is, its type, whom it calls, and every text, number and
//! operator right in it (a text may be a key), and which variable it reads, unless that one holds a
//! plain value. Not its place.
//!
//! Taken from the body as it prints itself, so nothing of it can be forgotten: what isn't known to
//! say nothing counts. The numbers of types and definitions, which are one check's, are named.
//!
//! The types the program declares say those of their fields, which may be found from bodies.

use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHasher};

use super::same::{telling_nothing, Piece, Tree};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Def, DefId, FnDef, TyId, TyKind};

/// For each of the program's own bodies, in order: its name, and the digest of each thing it says.
pub(super) type Says = Vec<(String, Vec<u64>)>;

/// Expressions that say nothing where they and all in them are plain.
const PLAIN: &[&str] = &[
    "Lit",
    "Local",
    "Unary",
    "Binary",
    "Logical",
    "If",
    "Assign",
    "CompoundAssign",
    "Block",
];

#[derive(Default)]
struct Names {
    /// Where what is said is shown: each digest with its kind and its type.
    shown: Option<Vec<String>>,
    types: FxHashMap<u32, (String, bool)>,
    defs: FxHashMap<u32, String>,
}

/// An expression or a statement being read.
struct Part {
    /// How deep in brackets it began.
    depth: usize,
    expr: bool,
    h: FxHasher,
    kind: Option<String>,
    ty: Option<u32>,
    /// All in it so far says nothing.
    quiet: bool,
}

/// What the bodies of the program's own code say, after the bodies' check; and where `show`, each
/// digest with the kind and the type of what is said.
pub(super) fn of(cx: &mut Ctx, show: bool) -> (Says, Vec<String>) {
    let mut names = Names {
        shown: show.then(Vec::new),
        ..Names::default()
    };
    let mut out = vec![];
    for i in 0..cx.defs.len() {
        let d = DefId(i as u32);
        let module = match &cx.info[i] {
            DefInfo::Fn(f) => Some(f.module),
            DefInfo::Global(g) => Some(g.module),
            DefInfo::Adt(a) => Some(a.module),
            _ => None,
        };
        let Some(m) = module.filter(|&m| !cx.scopes[m].is_std) else {
            continue;
        };
        let def = cx.defs[i].take();
        let said = match &def {
            Some(Def::Fn(f)) => Some(names.function(cx, f)),
            Some(Def::Global(g)) => {
                let mut said = names.said(cx, &format!("{:?}", g.init), &[]);
                said.push(digest(&names.ty(cx, g.ty.0).0));
                Some(said)
            }
            Some(Def::Adt(a)) => {
                let field = |f: &crate::hir::FieldDef| digest(&(&f.name, &names.ty(cx, f.ty.0).0));
                Some(a.fields.iter().map(field).collect())
            }
            _ => None,
        };
        cx.defs[i] = def;
        if let Some(said) = said {
            let name = names.def(cx, d).to_string();
            out.push((format!("{}::{name}", cx.modules[m].path), said));
        }
    }
    (out, names.shown.unwrap_or_default())
}

pub(super) fn digest(x: &(impl Hash + ?Sized)) -> u64 {
    let mut h = FxHasher::default();
    x.hash(&mut h);
    h.finish()
}

fn def_name(cx: &Ctx, d: DefId) -> Option<String> {
    match &cx.info[d.0 as usize] {
        DefInfo::Fn(f) => Some(f.name.clone()),
        DefInfo::Adt(a) => Some(a.qual_name.clone()),
        DefInfo::Iface(i) => Some(i.name.clone()),
        DefInfo::Global(g) => Some(g.name.clone()),
        _ => None,
    }
}

impl Names {
    /// What others read of `f` without its body (what it takes, gives, throws and captures), then
    /// what the body says.
    fn function(&mut self, cx: &mut Ctx, f: &FnDef) -> Vec<u64> {
        let locals: Vec<TyId> = f.body.locals.iter().map(|l| l.ty).collect();
        let mut h = FxHasher::default();
        self.ty(cx, f.ret.0).0.hash(&mut h);
        (f.throws.map(|t| self.ty(cx, t.0).0.clone())).hash(&mut h);
        (f.generics, f.is_async, f.is_generator).hash(&mut h);
        for c in &f.captures {
            let inner = c.inner.0 as usize;
            self.ty(cx, locals[inner].0).0.hash(&mut h);
            f.body.locals[inner].name.hash(&mut h);
        }
        let mut out = vec![h.finish()];
        out.extend(self.said(cx, &format!("{:?}", f.params), &locals));
        out.extend(self.said(cx, &format!("{:?}", f.body.block), &locals));
        out
    }

    fn def(&mut self, cx: &Ctx, d: DefId) -> &str {
        self.defs.entry(d.0).or_insert_with(|| {
            let name = def_name(cx, d).unwrap_or_default();
            // A closure's number counts those made before it.
            name.trim_end_matches(|c: char| c.is_ascii_digit())
                .to_string()
        })
    }

    /// Type `n` as it is shown, and whether its values are plain.
    fn ty(&mut self, cx: &mut Ctx, n: u32) -> &(String, bool) {
        self.types.entry(n).or_insert_with(|| {
            let t = TyId(n);
            let plain = matches!(cx.ty.kind(t), TyKind::Str | TyKind::Unit | TyKind::Never)
                || matches!(
                    cx.ty.kind(t),
                    TyKind::Bool | TyKind::Int(_) | TyKind::Float(_)
                );
            (cx.display(t), plain)
        })
    }

    /// What the printed tree `text` of a body with the variables `locals` says.
    fn said(&mut self, cx: &mut Ctx, text: &str, locals: &[TyId]) -> Vec<u64> {
        // The number of each variable among those that hold no plain value.
        let mut ranks = vec![];
        let mut rank = 0u32;
        for l in locals {
            rank += u32::from(!self.ty(cx, l.0).1);
            ranks.push(rank);
        }
        let whole = Part {
            depth: 0,
            expr: false,
            h: FxHasher::default(),
            kind: None,
            ty: None,
            quiet: false,
        };
        let (mut parts, mut depth, mut out) = (vec![whole], 0, vec![]);
        let (mut name, mut field) = ("", "");
        let mut tree = Tree::of(text);
        while let Some(p) = tree.next() {
            let x = match p {
                Piece::Text(x, _) => {
                    let top = parts.last_mut().expect("the whole");
                    x.hash(&mut top.h);
                    // It may be a key, a tag or a name, also where a variable holds it.
                    top.quiet &= telling_nothing(x.trim_matches('"'));
                    continue;
                }
                Piece::Plain(x) => x,
            };
            let inner = parts.len() > 1;
            let top = parts.last_mut().expect("the whole");
            match x {
                "{" | "(" | "[" => {
                    depth += 1;
                    if x == "{" && matches!(name, "Expr" | "Stmt") {
                        parts.push(Part {
                            depth,
                            expr: name == "Expr",
                            h: FxHasher::default(),
                            kind: None,
                            ty: None,
                            quiet: true,
                        });
                    } else {
                        x.hash(&mut top.h);
                    }
                    name = "";
                }
                "}" | ")" | "]" => {
                    depth -= 1;
                    if x == "}" && inner && top.depth == depth + 1 {
                        let part = parts.pop().expect("not the whole");
                        self.end(cx, part, parts.last_mut().expect("the whole"), &mut out);
                    } else {
                        x.hash(&mut top.h);
                    }
                    name = "";
                }
                "TyId" | "DefId" | "LocalId" => {
                    let _ = tree.next();
                    let n = match tree.next() {
                        Some(Piece::Plain(n)) => n.parse::<u32>().unwrap_or(u32::MAX),
                        _ => u32::MAX,
                    };
                    let _ = tree.next();
                    match x {
                        "TyId" => {
                            if field == "ty" && top.depth == depth && top.ty.is_none() {
                                top.ty = Some(n);
                            }
                            self.ty(cx, n).0.hash(&mut top.h);
                        }
                        "DefId" => self.def(cx, DefId(n)).hash(&mut top.h),
                        _ => {
                            let ty = locals.get(n as usize).map_or(u32::MAX, |t| t.0);
                            if ty != u32::MAX {
                                let (shown, plain) = self.ty(cx, ty);
                                shown.hash(&mut top.h);
                                if !*plain {
                                    top.quiet = false;
                                    ranks[n as usize].hash(&mut top.h);
                                }
                            }
                        }
                    }
                    name = "";
                }
                ":" => {
                    field = name;
                    name = "";
                }
                "," => name = "",
                _ => {
                    if field == "kind" && top.depth == depth && top.kind.is_none() {
                        top.kind = Some(x.to_string());
                    }
                    // The name of a part that begins is said by its end.
                    if !matches!(x, "Expr" | "Stmt") {
                        x.hash(&mut top.h);
                    }
                    name = x;
                }
            }
        }
        out.push(parts.pop().expect("the whole").h.finish());
        out
    }

    /// `part` ended, in `within`: what it says is added to `out`.
    fn end(&mut self, cx: &mut Ctx, part: Part, within: &mut Part, out: &mut Vec<u64>) {
        let kind = part.kind.as_deref().unwrap_or_default();
        let quiet = part.quiet
            && match part.expr {
                true => PLAIN.contains(&kind) && part.ty.is_some_and(|t| self.ty(cx, t).1),
                false => matches!(kind, "Let" | "Expr"),
            };
        if quiet {
            // Where it stands, a value of its type does.
            if part.expr {
                let ty = part.ty.unwrap_or(u32::MAX);
                self.ty(cx, ty).0.hash(&mut within.h);
                // A number or a text given to something that isn't plain: an index, a key.
                if kind == "Lit" {
                    part.h.finish().hash(&mut within.h);
                }
            }
            return;
        }
        if self.shown.is_some() {
            let ty = part.ty.map(|t| self.ty(cx, t).0.replace(' ', ""));
            let shown = self.shown.as_mut().expect("asked just above");
            shown.push(format!(
                "{:x} {kind}:{}",
                part.h.finish(),
                ty.unwrap_or_default()
            ));
        }
        within.quiet = false;
        "said".hash(&mut within.h);
        out.push(part.h.finish());
    }
}
