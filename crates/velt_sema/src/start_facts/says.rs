//! What a checked body says to the rest of the program (#7066), in order.
//!
//! The passes over the whole program come to their facts by what bodies do with objects, functions,
//! `any`s and errors. What only looks at values says nothing to them:
//! - an expression made of plain values (numbers, texts, booleans): `n * 2 + 1` may become another. But
//!   a text does that could be a name ([`telling_nothing`]). Of one that could not and that stands once
//!   in the program, it doesn't matter which one it is, nor of one that is only handed on
//!   ([`is_value`]);
//! - reading a variable or a field, a test for `null`, an `if` or a loop over such, a variable declared or
//!   set, where every value is plain, an instance of a class, or an array or a `T | null` of such
//!   ([`Held::Inert`]), and nothing is converted: no interface, record, function, `any`, promise or
//!   union, whose types carry what is found.
//!
//! A direct call that takes and gives such values says one thing: that it may throw. So it is said apart,
//! with whom it calls ([`Item::callee`]), and counts unless that one never throws ([`Said`]).
//!
//! Everything else counts, in order: what it is, its type, whom it calls, what is converted, thrown,
//! compared by identity or written to a field, every text, number and operator right in it (a text may be
//! a key), and which variables it takes. Not its place. So does whatever has something in it that counts.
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
use crate::hir::{AdtKind, Def, DefId, FnDef, LocalDef, TyId, TyKind};

/// One thing a body says.
#[derive(Clone, Copy)]
pub(super) struct Item {
    pub(super) digest: u64,
    /// Of a call that says only that it may throw: whom it calls.
    pub(super) callee: Option<u64>,
    /// Said besides all that was said before, it takes nothing away from what was found ([`ADDS`]).
    pub(super) adds: bool,
}

/// What the bodies of a program say.
#[derive(Default)]
pub(super) struct Says {
    /// Of each of the program's own bodies, in order, its name and what it says.
    pub(super) bodies: Vec<(String, Vec<Item>)>,
    /// The functions behind each [`Item::callee`].
    pub(super) callees: FxHashMap<u64, Vec<DefId>>,
}

/// What a type's values are to the rest of the program.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Held {
    /// A number, a text, a boolean, nothing.
    Plain,
    /// An instance of a class, or an array or a `T | null` of such or of plain ones.
    Inert,
    Telling,
}

/// Expressions that say nothing where they are inert and all in them says nothing.
const LOOKS: &[&str] = &[
    "Local",
    "Field",
    "Index",
    "If",
    "Match",
    "Logical",
    "Lit",
    "WrapSome",
    "UnwrapSome",
    "Block",
];

/// Statements likewise.
const LOOKING: &[&str] = &["Let", "LetPat", "Expr", "If", "While", "Block"];

/// Those that leave a block: what follows an `if` with one is still said.
const LEAVES: &[&str] = &["Return", "Break", "Continue"];

/// Expressions and statements that, added to a program, only add to what is found: they read, call,
/// make and convert. Not those that may take away: a write (a view of the object is refused), a
/// comparison by identity, `delete` and the other operations, a `try`.
const ADDS: &[&str] = &[
    "Local",
    "Field",
    "Index",
    "If",
    "Match",
    "Logical",
    "Lit",
    "Unary",
    "WrapSome",
    "UnwrapSome",
    "UnwrapVariant",
    "Variant",
    "Block",
    "Global",
    "FnRef",
    "Closure",
    "Call",
    "New",
    "AdtLit",
    "ArrayLit",
    "ConstArray",
    "Tuple",
    "Await",
    "Upcast",
    "ToDyn",
    "Throw",
    "Let",
    "LetPat",
    "Expr",
    "Return",
    "While",
    "ForOf",
    "Break",
    "Continue",
];

/// The operations likewise: they print, read, copy, or look into an `any`.
const READS: &[&str] = &[
    "Print",
    "PrintErr",
    "ToString",
    "ErrorText",
    "Inspect",
    "InspectNested",
    "StrConcat",
    "TemplateToString",
    "ConcatToString",
    "StrLen",
    "StrAt",
    "StrCharCodeAt",
    "ArrayLen",
    "ArrayWithCapacity",
    "Truthy",
    "IsNull",
    "IsNullish",
    "Share",
    "Clone",
    "Exit",
    "Panic",
    "DateNow",
    "PerfNow",
    "Sqrt",
    "Floor",
    "Ceil",
    "Round",
    "Trunc",
    "FAbs",
    "ToAny",
    "AnyTo",
    "AnyGet",
    "AnyIndex",
    "AnyCall",
    "AnyApply",
    "AnyTypeof",
    "AnyTruthy",
];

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

struct Names<'t> {
    /// How often a text stands in the program ([`super::same::runs`]).
    texts: &'t FxHashMap<&'t str, u32>,
    /// Where what is said is shown: each digest with its kind and its type.
    shown: Option<Vec<String>>,
    types: FxHashMap<u32, (String, Held)>,
    defs: FxHashMap<u32, String>,
    callees: FxHashMap<u64, Vec<DefId>>,
}

/// An expression or a statement being read.
struct Part {
    /// How deep in brackets it began.
    depth: usize,
    expr: bool,
    h: FxHasher,
    kind: Option<String>,
    ty: Option<u32>,
    /// Of a direct call, whom it calls.
    callee: Option<DefId>,
    /// Of a call, whether it only joins texts, and whether it is another operation.
    joins: bool,
    operates: bool,
    /// All in it so far says nothing.
    quiet: bool,
    /// The kind of the first expression in it, and whether all of them are plain.
    first: Option<String>,
    bare: bool,
}

/// What the bodies of the program's own code say, after the bodies' check; and where `show`, each
/// digest with the kind and the type of what is said.
pub(super) fn of(cx: &mut Ctx, texts: &FxHashMap<&str, u32>, show: bool) -> (Says, Vec<String>) {
    let mut names = Names {
        shown: show.then(Vec::new),
        texts,
        types: FxHashMap::default(),
        defs: FxHashMap::default(),
        callees: FxHashMap::default(),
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
                said.push(Item::of(digest(&names.ty(cx, g.ty.0).0)));
                Some(said)
            }
            Some(Def::Adt(a)) => {
                let field = |f: &crate::hir::FieldDef| {
                    Item::of(digest(&(&f.name, &names.ty(cx, f.ty.0).0)))
                };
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
    let says = Says {
        bodies: out,
        callees: names.callees,
    };
    (says, names.shown.unwrap_or_default())
}

/// Is what `tree` just read in a number or a text that is only handed on: given to a function of the
/// program's own, or held by a field or an array? No name is looked up by it while compiling, as one is
/// by a text given to a function of std or an operation (`delete o["a"]`).
fn is_value(cx: &Ctx, tree: &Tree, parts: &[Part]) -> bool {
    let [around @ .., (_, "kind", _), ("Lit", ..), ("Str" | "Int" | "Float", ..)] =
        &tree.within[..]
    else {
        return false;
    };
    let mut calls = (parts.iter().rev()).filter(|p| p.kind.as_deref() == Some("Call"));
    for w in around.iter().rev() {
        match (w.0, w.1) {
            ("" | "Expr" | "Some" | "Block" | "ToDyn" | "WrapSome" | "Upcast", _) => {}
            // As a member of a union, which its type chose.
            ("If", "then" | "els") | ("Variant", "args") => {}
            ("AdtLit", "fields") | ("ArrayLit" | "Tuple", _) | ("Assign", "value") => return true,
            ("Call", "args") => {
                let own = |d: DefId| cx.try_fn(d).is_some_and(|f| !cx.scopes[f.module].is_std);
                match calls.next() {
                    // Joined with others: what the whole is used for says it.
                    Some(c) if c.joins => {}
                    c => return c.and_then(|c| c.callee).is_some_and(own),
                }
            }
            _ => return false,
        }
    }
    false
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

impl Item {
    fn of(digest: u64) -> Item {
        Item {
            digest,
            callee: None,
            adds: true,
        }
    }
}

impl Names<'_> {
    /// What others read of `f` without its body (what it takes, gives, throws and captures), then
    /// what the body says.
    fn function(&mut self, cx: &mut Ctx, f: &FnDef) -> Vec<Item> {
        let locals = &f.body.locals;
        let mut h = FxHasher::default();
        self.ty(cx, f.ret.0).0.hash(&mut h);
        (f.throws.map(|t| self.ty(cx, t.0).0.clone())).hash(&mut h);
        (f.generics, f.is_async, f.is_generator).hash(&mut h);
        for c in &f.captures {
            let inner = c.inner.0 as usize;
            self.ty(cx, locals[inner].ty.0).0.hash(&mut h);
            locals[inner].name.hash(&mut h);
        }
        let mut out = vec![Item::of(h.finish())];
        out.extend(self.said(cx, &format!("{:?}", f.params), locals));
        out.extend(self.said(cx, &format!("{:?}", f.body.block), locals));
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

    /// Type `n` as it is shown, and what its values are.
    fn ty(&mut self, cx: &mut Ctx, n: u32) -> &(String, Held) {
        if !self.types.contains_key(&n) {
            let held = self.held(cx, TyId(n));
            let shown = cx.display(TyId(n));
            self.types.insert(n, (shown, held));
        }
        &self.types[&n]
    }

    fn held(&mut self, cx: &mut Ctx, t: TyId) -> Held {
        let of = match cx.ty.kind(t).clone() {
            TyKind::Str | TyKind::Unit | TyKind::Never => return Held::Plain,
            TyKind::Bool | TyKind::Int(_) | TyKind::Float(_) => return Held::Plain,
            TyKind::Array(of) | TyKind::Option(of, _) => vec![of],
            TyKind::Adt(d, args) if cx.adt(d).is_some_and(|a| a.kind == AdtKind::Class) => args,
            _ => return Held::Telling,
        };
        (of.into_iter().map(|t| self.ty(cx, t.0).1)).fold(Held::Inert, Held::max)
    }

    /// What the printed tree `text` of a body with the variables `locals` says.
    fn said(&mut self, cx: &mut Ctx, text: &str, locals: &[LocalDef]) -> Vec<Item> {
        // Each variable by its name and type, and its number among those that have the same.
        let mut times: FxHashMap<u64, u32> = FxHashMap::default();
        let mut variables = vec![];
        for l in locals {
            let name = digest(&(&l.name, &self.ty(cx, l.ty.0).0));
            let n = times.entry(name).or_default();
            *n += 1;
            variables.push((l.ty.0, digest(&(name, *n))));
        }
        let whole = Part {
            depth: 0,
            expr: false,
            h: FxHasher::default(),
            kind: None,
            ty: None,
            callee: None,
            joins: false,
            operates: false,
            quiet: false,
            first: None,
            bare: true,
        };
        let (mut parts, mut depth, mut out) = (vec![whole], 0, vec![]);
        let (mut name, mut field) = ("", "");
        let mut tree = Tree::of(text);
        while let Some(p) = tree.next() {
            let value = is_value(cx, &tree, &parts);
            let x = match p {
                // Any other would do as well: its type is said.
                Piece::Text(..) if value => continue,
                Piece::Text(x, _) => {
                    let top = parts.last_mut().expect("the whole");
                    let text = x.trim_matches('"');
                    match self.texts.get(text) {
                        // Nothing else of the program has it, so none can be found by it.
                        Some(1) => "a text".hash(&mut top.h),
                        _ => text.hash(&mut top.h),
                    }
                    // Another may be a key, a tag or a name, also where a variable holds it.
                    top.quiet &= telling_nothing(text);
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
                            callee: None,
                            joins: false,
                            operates: false,
                            quiet: true,
                            first: None,
                            bare: true,
                        });
                    } else {
                        x.hash(&mut top.h);
                    }
                    (name, field) = ("", "");
                }
                "}" | ")" | "]" => {
                    depth -= 1;
                    if x == "}" && inner && top.depth == depth + 1 {
                        let part = parts.pop().expect("not the whole");
                        let within = parts.last_mut().expect("the whole");
                        // What is thrown in a `try` is another thing than after it.
                        let tries = tree.within.iter().filter(|w| w.0 == "Try").map(|w| w.1);
                        let tries = tries.collect();
                        self.end(cx, part, within, tries, &mut out);
                    } else {
                        x.hash(&mut top.h);
                    }
                    name = "";
                }
                "TyId" | "DefId" | "LocalId" => {
                    let called = matches!(tree.within[..], [.., (_, "callee", _), ("Def", ..)]);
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
                            } else {
                                top.quiet &= self.ty(cx, n).1 != Held::Telling;
                            }
                            self.ty(cx, n).0.hash(&mut top.h);
                        }
                        "DefId" => {
                            if called {
                                top.callee = Some(DefId(n));
                            }
                            self.def(cx, DefId(n)).hash(&mut top.h);
                        }
                        _ => {
                            if let Some(&(ty, which)) = variables.get(n as usize) {
                                match self.ty(cx, ty).1 {
                                    Held::Plain => self.ty(cx, ty).0.hash(&mut top.h),
                                    held => {
                                        which.hash(&mut top.h);
                                        top.quiet &= held == Held::Inert;
                                    }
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
                    if let [.., (_, "callee", _), ("Intrinsic", ..)] = tree.within[..] {
                        top.joins |= x == "StrConcat";
                        top.operates |= !READS.contains(&x);
                    }
                    // A test for a class, or for a member of a union.
                    top.quiet &= !matches!(x, "InstanceOf" | "Variant");
                    top.operates |= x == "InstanceOf";
                    // The name of a part that begins is said by its end.
                    if !matches!(x, "Expr" | "Stmt") && !value {
                        x.hash(&mut top.h);
                    }
                    name = x;
                }
            }
        }
        out.push(Item::of(parts.pop().expect("the whole").h.finish()));
        out
    }

    /// `part` ended, in `within`: what it says is added to `out`.
    fn end(
        &mut self,
        cx: &mut Ctx,
        part: Part,
        within: &mut Part,
        tries: Vec<&str>,
        out: &mut Vec<Item>,
    ) {
        let kind = part.kind.as_deref().unwrap_or_default();
        let held = match part.ty.filter(|_| part.expr) {
            Some(t) => self.ty(cx, t).1,
            None => Held::Telling,
        };
        let quiet = part.quiet
            && match (part.expr, held) {
                (true, Held::Telling) => false,
                // Set, but not a field of an object.
                (true, _) if kind.ends_with("Assign") => part.first.as_deref() == Some("Local"),
                (true, Held::Plain) if part.bare && PLAIN.contains(&kind) => true,
                (true, _) if kind == "Call" => {
                    part.callee.is_some() && part.ty.is_some_and(|t| TyId(t) != cx.ty.never)
                }
                (true, _) => LOOKS.contains(&kind),
                (false, _) if LEAVES.contains(&kind) => within.kind.as_deref() == Some("If"),
                (false, _) => LOOKING.contains(&kind),
            };
        if part.expr {
            within.first.get_or_insert_with(|| kind.to_string());
            within.bare &= held == Held::Plain;
        }
        if let Some(d) = part.callee.filter(|_| quiet && kind == "Call") {
            let module = cx.try_fn(d).map(|f| cx.modules[f.module].path.as_str());
            let callee = digest(&(module, def_name(cx, d)));
            let of = self.callees.entry(callee).or_default();
            if !of.contains(&d) {
                of.push(d);
            }
            let digest = digest(&(part.h.finish(), &tries));
            let callee = Some(callee);
            let adds = true;
            out.push(Item {
                digest,
                callee,
                adds,
            });
            if self.shown.is_some() {
                let name = self.def(cx, d).to_string();
                let shown = self.shown.as_mut().expect("asked just above");
                shown.push(format!("{digest:x} calls:{name}"));
            }
        }
        if quiet {
            match held {
                // Where it stands, a value of its type does.
                Held::Plain if kind != "Lit" => {
                    let ty = part.ty.unwrap_or(u32::MAX);
                    self.ty(cx, ty).0.hash(&mut within.h);
                }
                // A number or a text given to something that says more may be an index or a key, and
                // of an object it matters which one.
                _ if part.expr => part.h.finish().hash(&mut within.h),
                _ => {}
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
        // What an expression is made of is said by it as well. A block isn't told by its statements:
        // each stands for itself.
        if part.expr {
            part.h.finish().hash(&mut within.h);
        }
        out.push(Item {
            digest: digest(&(part.h.finish(), &tries)),
            callee: None,
            adds: ADDS.contains(&kind) && !part.operates,
        });
    }
}
