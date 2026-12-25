//! What a checked body says to the rest of the program (#7066), in order.
//!
//! The passes over the whole program come to their facts by what bodies do with objects, functions,
//! `any`s and errors. An expression made of plain values alone (numbers, texts, booleans; no call,
//! no object) says nothing to them, nor does a statement of such: `n * 2 + 1` may become another.
//! Everything else counts, in order: what it is, its type, whom it calls, and every text, number and
//! operator right in it (a text may be a key). Not its place, nor which variable it reads: only that
//! one's type.
//!
//! Taken from the body as it prints itself, so nothing of it can be forgotten: what isn't known to
//! say nothing counts. The numbers of types and definitions, which are one check's, are named.

use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHasher};

use super::same::{Piece, Tree};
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

/// What the bodies of the program's own code say, after the bodies' check.
pub(super) fn of(cx: &mut Ctx) -> Says {
    let mut names = Names::default();
    let mut out = vec![];
    for i in 0..cx.defs.len() {
        let d = DefId(i as u32);
        let module = (cx.try_fn(d).map(|f| f.module)).or_else(|| cx.global(d).map(|g| g.module));
        let Some(m) = module.filter(|&m| !cx.scopes[m].is_std) else {
            continue;
        };
        let def = cx.defs[i].take();
        let said = match &def {
            Some(Def::Fn(f)) => Some(names.function(cx, f)),
            Some(Def::Global(g)) => Some(names.said(cx, &format!("{:?}", g.init), &[])),
            _ => None,
        };
        cx.defs[i] = def;
        if let Some(said) = said {
            let name = names.def(cx, d).to_string();
            out.push((format!("{}::{name}", cx.modules[m].path), said));
        }
    }
    out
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
    /// What others read of `f` without its body (its result, its errors, what it captures), then
    /// what the body says.
    fn function(&mut self, cx: &mut Ctx, f: &FnDef) -> Vec<u64> {
        let locals: Vec<TyId> = f.body.locals.iter().map(|l| l.ty).collect();
        let mut h = FxHasher::default();
        self.ty(cx, f.ret.0).0.hash(&mut h);
        (f.throws.map(|t| self.ty(cx, t.0).0.clone())).hash(&mut h);
        for c in &f.captures {
            self.ty(cx, locals[c.inner.0 as usize].0).0.hash(&mut h);
        }
        let mut out = vec![h.finish()];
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
                    x.hash(&mut parts.last_mut().expect("the whole").h);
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
                                top.quiet &= *plain;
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
            }
            return;
        }
        within.quiet = false;
        "said".hash(&mut within.h);
        out.push(part.h.finish());
    }
}
