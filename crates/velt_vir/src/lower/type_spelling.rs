//! The text of a type in symbols (`keys.rs`): one spelling per type, each part spelled once.
//!
//! Types refer to each other (a syntax tree has dozens that do), so a spelling that follows
//! every reference doubles at each step (#5597). Here a type is first read into a graph
//! ([`Graph`]), equal parts as one node, and then written ([`Writer`]): a larger part that is
//! mentioned again is written once, labelled `#0=` where it stands, and `#0` after that. Labels
//! are written, not counted, so a text reads back in one way.
//!
//! Which types are one node is what lowering takes for one type (`Cx::canon`):
//! - An object type or a union is its members, whichever definition a program made of it.
//! - One that reaches itself (`interface Tree { kids: Tree[] }`, `type Json = … | Json[]`) is its
//!   definition at its arguments: two such types of one shape are two types. Its text ends in a
//!   hash of the definition's name (`@…`), which says what the program calls it.

use std::cell::RefCell;
use std::fmt::Write as _;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{AdtKind, Def, DefId, FloatTy, Nothing, TyId, TyKind, TyOp};

use super::keys::{int_key, lit_key};
use super::types::UNION_VIEW_VARIANT;
use super::Cx;
use crate::tls::stable_id;

/// A part with at most this many nodes is written out at every mention.
const SMALL: u32 = 6;

/// What spelling a program's types found.
#[derive(Default)]
pub(super) struct Spellings {
    /// The object types and unions looked at, and whether they reach themselves.
    cyclic: RefCell<FxHashMap<DefId, bool>>,
    /// The types spelled: the pieces of a type's glue ask for it once each.
    texts: RefCell<FxHashMap<TyId, String>>,
}

/// A type of a [`Graph`]: an index.
type Id = usize;

/// How a node's parts are written.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Form {
    /// The text itself, without parts.
    Leaf(String),
    /// `name<parts>`.
    Args(String),
    /// `part[]`.
    Array,
    /// `[parts]`.
    Tuple,
    /// `{ name: part; … }`: the names, with `?` or `??`.
    Object(Vec<String>),
    /// `part | …`, in one order whatever the definition's is.
    Union,
    /// `fn(params) => return throws error`: the last two parts are the return and the error.
    Function { rest: bool },
    /// A definition that reaches itself, at its arguments (the parts). Its members are in
    /// [`Graph::bodies`].
    Cyclic(DefId),
}

impl Form {
    fn cyclic(&self) -> Option<DefId> {
        match self {
            Form::Cyclic(d) => Some(*d),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Node {
    form: Form,
    parts: Vec<Id>,
}

/// A type read into nodes, equal parts as one.
struct Graph<'a, 'h> {
    cx: &'a Cx<'h>,
    nodes: Vec<Node>,
    ids: FxHashMap<Node, Id>,
    /// Per node how many nodes writing it out takes, up to [`SMALL`]` + 1`: more, or a
    /// definition that reaches itself.
    sizes: Vec<u32>,
    /// The members of each `Cyclic` node, once read: an `Object` or a `Union`.
    bodies: FxHashMap<Id, Id>,
    /// The nodes of the types read, by the type arguments they were read with.
    read: FxHashMap<(TyId, Vec<Id>), Id>,
    /// The unions' order keys ([`Graph::order`]).
    orders: FxHashMap<Id, String>,
}

impl Cx<'_> {
    /// The spelling of `t` (module docs), e.g. `i64`, `Map<string, Point[]>`, `Box<i64>`.
    pub(super) fn spell_type(&self, t: TyId) -> String {
        super::record::answer("spelling", t, |_| self.find_spelling(t))
    }

    fn find_spelling(&self, t: TyId) -> String {
        if let Some(text) = self.spellings.texts.borrow().get(&t) {
            return text.clone();
        }
        let text = self.spell_anew(t);
        // Not one with a placeholder (a type parameter to the type table), whose name can change.
        if !self.mentions_params(t) {
            self.spellings.texts.borrow_mut().insert(t, text.clone());
        }
        text
    }

    fn spell_anew(&self, t: TyId) -> String {
        let mut g = Graph {
            cx: self,
            nodes: vec![],
            ids: FxHashMap::default(),
            sizes: vec![],
            bodies: FxHashMap::default(),
            read: FxHashMap::default(),
            orders: FxHashMap::default(),
        };
        let root = g.ty(t, &[]);
        g.read_bodies(root);
        Writer::new(&g, root).text(root)
    }

    /// Does object type or union `d` reach itself through object types and unions?
    fn cyclic(&self, d: DefId) -> bool {
        if let Some(&known) = self.spellings.cyclic.borrow().get(&d) {
            return known;
        }
        let mut seen = FxHashSet::default();
        let mut todo = self.members(d);
        let mut found = false;
        while let Some(t) = todo.pop() {
            if !seen.insert(t) {
                continue;
            }
            // The definitions' own types: none is a placeholder.
            match self.hir.types().kind(t) {
                TyKind::Adt(x, _) if *x == d => {
                    found = true;
                    break;
                }
                TyKind::Adt(x, args) => {
                    todo.extend(self.members(*x));
                    todo.extend(args);
                }
                k => todo.extend(parts_of(k)),
            }
        }
        self.spellings.cyclic.borrow_mut().insert(d, found);
        found
    }

    /// The types an object type or a union holds; none for any other definition.
    fn members(&self, d: DefId) -> Vec<TyId> {
        match self.hir.def(d) {
            Def::Adt(a) if a.kind == AdtKind::Anon => a.fields.iter().map(|f| f.ty).collect(),
            Def::Enum(e) if e.is_union => e.variants.iter().map(|v| v.payload[0]).collect(),
            _ => vec![],
        }
    }
}

/// The types `k` is made of (an `Adt`'s: its arguments).
fn parts_of(k: &TyKind) -> Vec<TyId> {
    match k {
        TyKind::Adt(_, ts) | TyKind::Dyn(_, ts) | TyKind::Op(_, ts) | TyKind::Tuple(ts) => {
            ts.clone()
        }
        TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) | TyKind::Ptr(e) => vec![*e],
        TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => vec![*a, *b],
        TyKind::FnPtr {
            params,
            ret,
            throws,
            ..
        } => params.iter().copied().chain([*ret, *throws]).collect(),
        _ => vec![],
    }
}

impl Graph<'_, '_> {
    fn node(&mut self, form: Form, parts: Vec<Id>) -> Id {
        let node = Node { form, parts };
        if let Some(&id) = self.ids.get(&node) {
            return id;
        }
        let size = match node.form {
            Form::Cyclic(_) => SMALL + 1,
            _ => (node.parts.iter()).fold(1, |n, &p| (n + self.sizes[p]).min(SMALL + 1)),
        };
        self.nodes.push(node.clone());
        self.sizes.push(size);
        self.ids.insert(node, self.nodes.len() - 1);
        self.nodes.len() - 1
    }

    fn leaf(&mut self, text: impl Into<String>) -> Id {
        self.node(Form::Leaf(text.into()), vec![])
    }

    fn each(&mut self, ts: &[TyId], env: &[Id]) -> Vec<Id> {
        ts.iter().map(|&t| self.ty(t, env)).collect()
    }

    fn args(&mut self, name: impl Into<String>, ts: &[TyId], env: &[Id]) -> Id {
        let parts = self.each(ts, env);
        self.node(Form::Args(name.into()), parts)
    }

    /// The node of `t`, whose type parameter `n` is `env[n]`.
    fn ty(&mut self, t: TyId, env: &[Id]) -> Id {
        let cx = self.cx;
        let kind = cx.types.kind(t);
        match kind {
            TyKind::Int(i) => return self.leaf(int_key(*i)),
            TyKind::Float(FloatTy::F32) => return self.leaf("f32"),
            TyKind::Float(FloatTy::F64) => return self.leaf("f64"),
            TyKind::Float(FloatTy::F16) => return self.leaf("f16"),
            TyKind::Float(FloatTy::BF16) => return self.leaf("bf16"),
            TyKind::Bool => return self.leaf("bool"),
            TyKind::Str => return self.leaf("string"),
            TyKind::Symbol => return self.leaf("symbol"),
            TyKind::Simd(s) => return self.leaf(s.name()),
            TyKind::Unit => return self.leaf("void"),
            TyKind::Never => return self.leaf("never"),
            TyKind::Error => return self.leaf("error"),
            TyKind::Closure(d) => return self.leaf(format!("closure {}", cx.def_name(*d))),
            TyKind::Param(_) if cx.is_ph(t) => return self.leaf(cx.ph_name(t)),
            TyKind::Param(n) => {
                return match env.get(*n as usize) {
                    Some(&id) => id,
                    None => self.leaf(format!("${n}")),
                }
            }
            TyKind::Literal(v) => return self.leaf(lit_key(v)),
            // Sema replaces every error-set variable before lowering.
            TyKind::Op(TyOp::ErrSite(n), _) => return self.leaf(format!("errsite{n}")),
            _ => {}
        }
        if let Some(&id) = self.read.get(&(t, env.to_vec())) {
            return id;
        }
        let id = match kind {
            // Only in a generic def's own fields: an instance's are reduced (`Cx::subst`).
            TyKind::Op(op, ts) => self.args(op_name(op), ts, env),
            TyKind::Adt(d, ts) => self.adt(t, *d, ts, env),
            TyKind::Dyn(d, ts) => {
                // A generic function type is named by its text, which would run into what follows:
                // `(<T>(T) => T)[]` is not `<T>(T) => T[]`.
                let name = cx.def_name(*d);
                let name = match name.contains("=>") {
                    true => format!("dyn ({name})"),
                    false => format!("dyn {name}"),
                };
                self.args(name, ts, env)
            }
            TyKind::Ptr(e) => self.args("Ptr", &[*e], env),
            TyKind::Map(k, v) => self.args("Map", &[*k, *v], env),
            TyKind::Option(e, n) => {
                // `T | null` keeps its key; `T | undefined` prints and writes JSON differently.
                let name = match n {
                    Nothing::Null => "Option",
                    Nothing::Undefined => "OptionU",
                    Nothing::Both => "OptionNU",
                };
                self.args(name, &[*e], env)
            }
            TyKind::Result(a, b) => self.args("Result", &[*a, *b], env),
            TyKind::Promise(a, b) => self.args("Promise", &[*a, *b], env),
            TyKind::Shared(e) => self.args("shared", &[*e], env),
            TyKind::Array(e) => {
                let e = self.ty(*e, env);
                self.node(Form::Array, vec![e])
            }
            TyKind::Tuple(ts) => {
                let ts = self.each(ts, env);
                self.node(Form::Tuple, ts)
            }
            TyKind::FnPtr { rest, .. } => {
                let parts = self.each(&parts_of(kind), env);
                self.node(Form::Function { rest: *rest }, parts)
            }
            _ => unreachable!("a type without parts"),
        };
        self.read.insert((t, env.to_vec()), id);
        id
    }

    fn adt(&mut self, t: TyId, d: DefId, ts: &[TyId], env: &[Id]) -> Id {
        let cx = self.cx;
        let structural = match cx.hir.def(d) {
            Def::Adt(a) => a.kind == AdtKind::Anon,
            Def::Enum(e) => e.is_union,
            _ => false,
        };
        if !structural {
            // `Generator<T, E, never>` is spelled `Generator<T, E>`, as before `N` existed.
            let ts = match ts {
                [_, _, n] if cx.generator_obj_kind(t) == Some(false) => match cx.raw_kind(*n) {
                    TyKind::Never => &ts[..2],
                    _ => ts,
                },
                _ => ts,
            };
            return self.args(cx.def_name(d), ts, env);
        }
        let args = self.each(ts, env);
        match cx.cyclic(d) {
            true => self.node(Form::Cyclic(d), args),
            false => self.body(d, &args),
        }
    }

    /// The members of object type or union `d` at `args`, as a node.
    fn body(&mut self, d: DefId, args: &[Id]) -> Id {
        match self.cx.hir.def(d) {
            Def::Adt(a) => {
                let names = (a.fields.iter())
                    .map(|f| {
                        // `??` marks a presence field (`d?: T | null`), whose layout differs
                        // from `d?: T`'s although both read as `Option<T>`.
                        let q = match (f.optional, f.presence) {
                            (_, true) => "??",
                            (true, false) => "?",
                            (false, false) => "",
                        };
                        format!("{}{q}", field_name(&f.name))
                    })
                    .collect();
                let parts = a.fields.iter().map(|f| self.ty(f.ty, args)).collect();
                self.node(Form::Object(names), parts)
            }
            Def::Enum(e) => {
                let mut parts: Vec<Id> = vec![];
                for v in &e.variants {
                    let part = self.ty(v.payload[0], args);
                    parts.push(match v.name == UNION_VIEW_VARIANT {
                        true => self.node(Form::Args("view".into()), vec![part]),
                        false => part,
                    });
                }
                parts.sort_by_cached_key(|&p| self.order(p));
                self.node(Form::Union, parts)
            }
            _ => unreachable!("an object type or a union"),
        }
    }

    /// What a union's members are sorted by: the same for one type in every program, and
    /// different for two types. The text of a small one, as a reader would sort them; else the
    /// names of its fields and a hash of the whole.
    fn order(&mut self, id: Id) -> String {
        if let Some(o) = self.orders.get(&id) {
            return o.clone();
        }
        let Node { form, parts } = self.nodes[id].clone();
        let out = if self.sizes[id] <= SMALL {
            Writer::new(self, id).text(id)
        } else {
            let head = match &form {
                Form::Leaf(s) => s.clone(),
                Form::Args(s) => format!("{s}<"),
                Form::Array => "[]".into(),
                Form::Tuple => "[".into(),
                Form::Object(names) => format!("{{ {}", names.join("; ")),
                Form::Union => "|".into(),
                Form::Function { rest } => format!("fn{rest}"),
                Form::Cyclic(d) => self.cx.def_name(*d),
            };
            let mut text = head.clone();
            for &p in &parts {
                let _ = write!(text, "\0{}", self.order(p));
            }
            format!("{head}\0{:032x}", fnv128(&text))
        };
        self.orders.insert(id, out.clone());
        out
    }

    /// Reads the members of every definition that reaches itself and that `root` reaches. One whose
    /// types never end (`Layouts::endless`) is its name at its arguments: each member would be one
    /// more to read, and no code has a value of it.
    fn read_bodies(&mut self, root: Id) {
        let mut seen = FxHashSet::default();
        let mut todo = vec![root];
        while let Some(id) = todo.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Node { form, parts } = self.nodes[id].clone();
            let endless = &self.cx.lay.endless;
            let ends = |d: &DefId| endless.as_ref().is_none_or(|e| !e.contains(d));
            if let Some(d) = form.cyclic().filter(ends) {
                let body = self.body(d, &parts);
                self.bodies.insert(id, body);
                todo.push(body);
            }
            todo.extend(parts);
        }
    }
}

/// Writes nodes of a graph, a larger one that is mentioned again under a label.
struct Writer<'g, 'a, 'h> {
    g: &'g Graph<'a, 'h>,
    /// The nodes written under a label, and the label once it is given.
    labels: FxHashMap<Id, Option<usize>>,
    given: usize,
}

impl<'g, 'a, 'h> Writer<'g, 'a, 'h> {
    fn new(g: &'g Graph<'a, 'h>, root: Id) -> Self {
        let mut mentioned: FxHashSet<Id> = FxHashSet::default();
        let mut labels = FxHashMap::default();
        let mut todo = vec![root];
        while let Some(id) = todo.pop() {
            if !mentioned.insert(id) {
                if g.sizes[id] > SMALL {
                    labels.insert(id, None);
                }
                continue;
            }
            todo.extend(&g.nodes[id].parts);
            // The members of a definition are written in it, not mentioned.
            if let Some(&body) = g.bodies.get(&id) {
                todo.extend(&g.nodes[body].parts);
            }
        }
        Writer {
            g,
            labels,
            given: 0,
        }
    }

    fn text(&mut self, root: Id) -> String {
        let mut out = String::new();
        self.write(root, &mut out);
        out
    }

    fn write(&mut self, id: Id, out: &mut String) {
        if let Some(label) = self.labels.get_mut(&id) {
            if let Some(n) = label {
                let _ = write!(out, "#{n}");
                return;
            }
            *label = Some(self.given);
            let _ = write!(out, "#{}=", self.given);
            self.given += 1;
        }
        self.form(id, out);
    }

    fn form(&mut self, id: Id, out: &mut String) {
        let g = self.g;
        let Node { form, parts } = &g.nodes[id];
        match form {
            Form::Leaf(s) => out.push_str(s),
            Form::Args(name) => {
                out.push_str(name);
                self.args(parts, out);
            }
            Form::Array => {
                self.grouped(parts[0], out);
                out.push_str("[]");
            }
            Form::Tuple => {
                out.push('[');
                self.list(parts, out);
                out.push(']');
            }
            Form::Object(names) => {
                out.push_str("{ ");
                for (i, (name, &p)) in names.iter().zip(parts).enumerate() {
                    let _ = write!(out, "{}{name}: ", if i == 0 { "" } else { "; " });
                    self.write(p, out);
                }
                out.push_str(" }");
            }
            Form::Union => {
                for (i, &p) in parts.iter().enumerate() {
                    out.push_str(if i == 0 { "" } else { " | " });
                    self.grouped(p, out);
                }
            }
            Form::Function { rest } => {
                let (params, ends) = parts.split_at(parts.len() - 2);
                out.push_str(if *rest { "fn...(" } else { "fn(" });
                self.list(params, out);
                out.push_str(") => ");
                self.grouped(ends[0], out);
                out.push_str(" throws ");
                self.grouped(ends[1], out);
            }
            Form::Cyclic(d) => {
                out.push('(');
                if let Some(&body) = g.bodies.get(&id) {
                    self.form(body, out);
                }
                out.push(')');
                self.args(parts, out);
                let _ = write!(out, "@{:016x}", stable_id(&g.cx.def_name(*d)));
            }
        }
    }

    /// `<parts>`, or nothing without parts.
    fn args(&mut self, parts: &[Id], out: &mut String) {
        if !parts.is_empty() {
            out.push('<');
            self.list(parts, out);
            out.push('>');
        }
    }

    fn list(&mut self, parts: &[Id], out: &mut String) {
        for (i, &p) in parts.iter().enumerate() {
            out.push_str(if i == 0 { "" } else { ", " });
            self.write(p, out);
        }
    }

    /// `id` where a union, a function or a label would run into what follows: in parentheses then
    /// (`(#0=T)[]`, where `#0` is `T`, is not `#0=T[]`).
    fn grouped(&mut self, id: Id, out: &mut String) {
        let labelled = self.labels.get(&id);
        let runs = match labelled {
            Some(given) => given.is_none(),
            None => matches!(self.g.nodes[id].form, Form::Union | Form::Function { .. }),
        };
        if !runs {
            return self.write(id, out);
        }
        out.push('(');
        self.write(id, out);
        out.push(')');
    }
}

/// The name of a type-level form in a key.
fn op_name(op: &TyOp) -> String {
    match op {
        TyOp::Alias(a) => format!("op{a}"),
        TyOp::Intersect => "op&".into(),
        TyOp::Spread => "op...".into(),
        TyOp::Assign => "opassign".into(),
        TyOp::Convert(c) => format!("opas{c}"),
        TyOp::Inline(i) => format!("opi{i}"),
        TyOp::TupleRest(k) => format!("op[{k}]"),
        TyOp::ErrSite(n) => format!("errsite{n}"),
    }
}

/// A field's name in a key: quoted when it could be read as something else (`"a: f64; b"`).
fn field_name(name: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '#');
    match !name.is_empty() && name.chars().all(plain) {
        true => name.to_string(),
        false => format!("{name:?}"),
    }
}

/// The 128-bit FNV-1a hash of `s`: the same on every machine.
fn fnv128(s: &str) -> u128 {
    s.bytes()
        .fold(0x6c62_272e_07bb_0142_62b8_2175_6295_c58d, |h, b| {
            (h ^ u128::from(b)).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b)
        })
}

#[cfg(test)]
#[path = "type_spelling_tests.rs"]
mod tests;
