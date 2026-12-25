//! What things are called in a printed text. A function, struct or constant is its name in Velt and a tag:
//! a hash of its text and of all the text it uses (docs/internals/design/gpu.md "Names"). So one
//! function has one name and text in every program, whatever else is in it, and two that differ
//! never meet, which lets a library put several texts into one.

use rustc_hash::{FxHashMap, FxHashSet};

use super::ir::{
    self, Array, Buffer, Expr, Form, Func, FuncId, Item, Place, Program, StmtKind, Struct,
    StructId, Ty,
};
use super::target::{Names, Target, Text};
use crate::hir::DefId;

/// Prefixes no printed name begins with: the library's and the compiler's own.
const KEPT_PREFIXES: [&str; 2] = ["gpu_", "velt_"];

/// Letters and digits of a tag; more only where two texts of a program have one tag.
const TAG_LEN: usize = 6;

/// The names of a program's items.
#[derive(Debug, Default)]
pub(crate) struct ProgramNames {
    items: FxHashMap<Item, String>,
    roots: FxHashMap<DefId, (FuncId, Vec<String>)>,
    /// The fields of each struct.
    fields: Vec<Vec<String>>,
    /// The number of elements of each constant.
    tables: Vec<usize>,
}

fn field(fields: &[Vec<String>], s: StructId, k: u32) -> String {
    (fields.get(s.0)).map_or(String::new(), |f| f[k as usize].clone())
}

/// What velt/gpu's vectors and matrices need has one text in every program, and a name without a tag.
fn vector_item(i: Item) -> Option<String> {
    let of = |ty| match ty {
        Ty::Vec(n) => Some((format!("vec{n}f"), format!("{n}"))),
        Ty::Ints(n) => Some((format!("vec{n}i"), format!("{n}i"))),
        Ty::Mat(n) => Some((format!("mat{n}f"), format!("{n}x{n}"))),
        _ => None,
    };
    match i {
        Item::Memory(t, _) => of(t).map(|(name, _)| format!("velt_{name}")),
        Item::Load(t, _) => of(t).map(|(_, size)| format!("velt_load{size}")),
        Item::Store(t, _) => of(t).map(|(_, size)| format!("velt_store{size}")),
        _ => None,
    }
}

impl Names for ProgramNames {
    fn item(&self, i: Item) -> String {
        (self.items.get(&i).cloned().or_else(|| vector_item(i))).unwrap_or_default()
    }

    fn buffer(&self, b: Buffer) -> String {
        let Some((f, params)) = self.roots.get(&b.root) else {
            return String::new();
        };
        let param = params.get(b.param as usize).map_or("", String::as_str);
        format!("{}_{param}", self.item(Item::Func(*f)))
    }

    fn table(&self, c: ir::ConstId) -> Option<usize> {
        self.tables.get(c.0).copied()
    }

    fn field(&self, s: StructId, k: u32) -> String {
        field(&self.fields, s, k)
    }
}

/// The names without tags, for the texts the tags are made of.
struct Plain<'p> {
    program: &'p Program,
    roots: &'p FxHashMap<DefId, (FuncId, Vec<String>)>,
    fields: &'p [Vec<String>],
}

impl Names for Plain<'_> {
    fn item(&self, i: Item) -> String {
        if let Some(name) = vector_item(i) {
            return name;
        }
        if let Item::Memory(Ty::Struct(s), form)
        | Item::Load(Ty::Struct(s), form)
        | Item::Store(Ty::Struct(s), form) = i
        {
            let name = self.item(Item::Struct(s));
            let name = match form {
                Form::Placed => format!("{name}_placed"),
                Form::Numbers => format!("{name}_numbers"),
            };
            return match i {
                Item::Load(..) => format!("load_{name}"),
                Item::Store(..) => format!("store_{name}"),
                _ => name,
            };
        }
        word(match i {
            Item::Memory(..) | Item::Load(..) | Item::Store(..) => unreachable!("ICE: named above"),
            Item::Struct(s) => &self.program.structs[s.0].name,
            Item::Const(c) => &self.program.consts[c.0].name,
            Item::Func(f) => &self.program.funcs[f.0].name,
        })
    }

    fn buffer(&self, b: Buffer) -> String {
        self.roots
            .get(&b.root)
            .map_or(String::new(), |(f, params)| {
                let param = params.get(b.param as usize).map_or("", String::as_str);
                format!("{}.{param}", self.item(Item::Func(*f)))
            })
    }

    fn table(&self, c: ir::ConstId) -> Option<usize> {
        Some(self.program.consts[c.0].len())
    }

    fn field(&self, s: StructId, k: u32) -> String {
        field(self.fields, s, k)
    }
}

/// Names everything `roots` reach: each a marked function, its checked form and the names of its
/// parameters.
pub(crate) fn name_all(
    program: &Program,
    target: &dyn Target,
    roots: &[(DefId, FuncId, Vec<String>)],
) -> ProgramNames {
    let roots: FxHashMap<DefId, (FuncId, Vec<String>)> = (roots.iter())
        .map(|(d, f, params)| (*d, (*f, params.iter().map(|p| word(p)).collect())))
        .collect();
    let fields: Vec<Vec<String>> = (program.structs.iter())
        .map(|s| field_names(s, target))
        .collect();
    let plain = Plain {
        program,
        roots: &roots,
        fields: &fields,
    };
    let structs = (0..program.structs.len()).flat_map(|s| {
        let t = Ty::Struct(StructId(s));
        let forms = program.forms_of(t).iter();
        let forms =
            forms.flat_map(move |&f| [Item::Memory(t, f), Item::Load(t, f), Item::Store(t, f)]);
        std::iter::once(Item::Struct(StructId(s))).chain(forms)
    });
    let consts = (0..program.consts.len()).map(|c| Item::Const(ir::ConstId(c)));
    let funcs = (0..program.funcs.len()).map(|f| Item::Func(FuncId(f)));
    let items: Vec<Item> = structs.chain(consts).chain(funcs).collect();
    let mut hashes = Hashes::default();
    for &i in &items {
        hashes.add(program, target, i, &plain);
    }
    let described: Vec<(Item, String, u64)> = (items.iter())
        .map(|&i| {
            let (own, root) = hashes.done[&i];
            // A helper's copy names the marked function's buffers.
            let root = root
                .and_then(|r| roots.get(&r))
                .map(|(f, _)| Item::Func(*f));
            let h = match root.and_then(|r| hashes.done.get(&r)) {
                Some((of, _)) => hash(&of.to_le_bytes(), own),
                None => own,
            };
            (i, plain.item(i), h)
        })
        .collect();
    let mut len = TAG_LEN;
    loop {
        let mut hashes: FxHashMap<String, u64> = FxHashMap::default();
        let mut items = FxHashMap::default();
        let mut meet = false;
        for (i, name, h) in &described {
            let tagged = format!("{name}_{}", tag(*h, len));
            meet |= *hashes.entry(tagged.clone()).or_insert(*h) != *h;
            items.insert(*i, tagged);
        }
        if !meet || len >= 2 * TAG_LEN {
            return ProgramNames {
                items,
                roots,
                fields,
                tables: program.consts.iter().map(|c| c.len()).collect(),
            };
        }
        len += 1;
    }
}

/// Of each item, a hash of its text without tags and of all it uses, and the marked function whose
/// buffers it or something it uses names.
#[derive(Default)]
struct Hashes {
    done: FxHashMap<Item, (u64, Option<DefId>)>,
}

impl Hashes {
    /// Adds `i`, after all it uses: a function is checked, and so numbered, after those it calls,
    /// and a struct after those it holds.
    fn add(&mut self, program: &Program, target: &dyn Target, i: Item, plain: &Plain) {
        let text = print(program, target, i, plain).text;
        let mut h = hash(text.as_bytes(), FNV_START);
        let mut root = None;
        let uses = uses(program, i);
        root = root.or(uses.buffer.map(|b| b.root));
        for u in uses.items {
            if let Some((of, r)) = self.done.get(&u) {
                h = hash(&of.to_le_bytes(), h);
                root = root.or(*r);
            }
        }
        self.done.insert(i, (h, root));
    }
}

const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a of `bytes`, going on from `h`.
fn hash(bytes: &[u8], h: u64) -> u64 {
    (bytes.iter()).fold(h, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

/// `len` letters and digits that stand for `h`.
fn tag(h: u64, len: usize) -> String {
    const DIGITS: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
    // Mixed, so that each digit depends on all of it.
    let h = (h ^ (h >> 32)).wrapping_mul(0xd6e8_feb8_6659_fd93);
    let h = h ^ (h >> 32);
    (0..len)
        .map(|k| char::from(DIGITS[(h >> (5 * k)) as usize & 31]))
        .collect()
}

/// Prints item `i` with `names`.
pub(crate) fn print(program: &Program, target: &dyn Target, i: Item, names: &dyn Names) -> Text {
    match i {
        Item::Memory(..) | Item::Load(..) | Item::Store(..) => target.memory(i, program, names),
        Item::Struct(s) => {
            let s = &program.structs[s.0];
            target.structure(s, &names.item(i), &field_names(s, target), names)
        }
        Item::Const(c) => target.constant(&program.consts[c.0], &names.item(i), names),
        Item::Func(f) => {
            let f = &program.funcs[f.0];
            let vars = var_names(f, target);
            target.function(f, &names.item(i), &vars, names, &program.atomic)
        }
    }
}

/// What `i` uses, each before what uses it, and last `i`.
pub(crate) fn used(program: &Program, i: Item) -> Vec<Item> {
    fn walk(program: &Program, i: Item, seen: &mut FxHashSet<Item>, out: &mut Vec<Item>) {
        if !seen.insert(i) {
            return;
        }
        for u in uses(program, i).items {
            walk(program, u, seen, out);
        }
        out.push(i);
    }
    let (mut seen, mut out) = (FxHashSet::default(), vec![]);
    walk(program, i, &mut seen, &mut out);
    out
}

/// What `i`, a marked function, uses, and the structs in its buffers, which their declarations name.
pub(crate) fn used_by_root(program: &Program, i: Item, buffers: &[Buffer]) -> Vec<Item> {
    let types = buffers.iter().filter_map(|b| program.buffers.get(b));
    let mut out: Vec<Item> = vec![];
    for t in types {
        match (program.in_buffer(*t), t) {
            (Some(form), _) => out.extend(used(program, Item::Memory(*t, form))),
            (None, Ty::Struct(s)) => out.extend(used(program, Item::Struct(*s))),
            _ => {}
        }
    }
    out.extend(used(program, i));
    let mut seen = FxHashSet::default();
    out.retain(|i| seen.insert(*i));
    out
}

/// The buffers `i`, or a function it uses, writes.
pub(crate) fn written(program: &Program, i: Item) -> FxHashSet<Buffer> {
    (used(program, i).into_iter())
        .flat_map(|u| uses(program, u).written)
        .collect()
}

/// The buffers whose length `i`, or a function it uses, asks for.
pub(crate) fn measured(program: &Program, i: Item) -> FxHashSet<Buffer> {
    (used(program, i).into_iter())
        .flat_map(|u| uses(program, u).measured)
        .collect()
}

#[derive(Default)]
struct Uses<'p> {
    program: Option<&'p Program>,
    /// In the order they are first named.
    items: Vec<Item>,
    written: Vec<Buffer>,
    measured: Vec<Buffer>,
    buffer: Option<Buffer>,
}

impl Uses<'_> {
    fn buffer(&mut self, b: Buffer) {
        self.buffer = Some(b);
        if let Some(t) = self.program.and_then(|p| p.buffers.get(&b)) {
            self.lying(*t, self.program.and_then(|p| p.in_buffer(*t)));
        }
    }

    /// A `t` in memory, in `form` or as it is.
    fn lying(&mut self, t: Ty, form: Option<Form>) {
        match form {
            Some(form) => self.items.push(Item::Memory(t, form)),
            None => self.ty(t),
        }
    }

    /// What the `form` of a `t` is declared with or, for the function `of` that makes the value of it
    /// or it of the value, needs.
    fn memory(&mut self, t: Ty, form: Form, of: Option<fn(Ty, Form) -> Item>) {
        if of.is_some() {
            self.items.push(Item::Memory(t, form));
            self.ty(t);
        }
        match t {
            Ty::Mat(n) => {
                let column = of.unwrap_or(Item::Memory)(Ty::Vec(n), Form::Numbers);
                self.items.push(column);
            }
            Ty::Struct(s) => {
                let Some(p) = self.program else { return };
                for (k, (_, field)) in p.structs[s.0].fields.iter().enumerate() {
                    match (of, p.field_form(t, k, *field, form)) {
                        (None, form) => self.lying(*field, form),
                        (Some(of), Some(form)) => self.items.push(of(*field, form)),
                        (Some(_), None) => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn ty(&mut self, t: Ty) {
        if let Ty::Struct(s) = t {
            self.items.push(Item::Struct(s));
        }
    }
}

impl ir::Visit for Uses<'_> {
    fn expr(&mut self, e: &Expr) {
        match e {
            Expr::Make(s, _) => self.items.push(Item::Struct(*s)),
            Expr::Load(t, form, _) => self.items.push(Item::Load(*t, *form)),
            Expr::Store(t, form, _) => self.items.push(Item::Store(*t, *form)),
            Expr::Const(c) | Expr::Elem(Array::Const(c), _) => self.items.push(Item::Const(*c)),
            Expr::Call(f, _) => self.items.push(Item::Func(*f)),
            Expr::AtomicAdd(b, _) => {
                self.written.push(*b);
                self.buffer(*b);
            }
            Expr::Len(b) => {
                self.measured.push(*b);
                self.buffer(*b);
            }
            Expr::Elem(Array::Buffer(b), _) | Expr::Texture(_, b, ..) => {
                self.buffer(*b);
            }
            _ => {}
        }
    }

    fn stmt(&mut self, s: &ir::Stmt) {
        match &s.kind {
            StmtKind::Call(f, _) => self.items.push(Item::Func(*f)),
            StmtKind::StoreTexel(b, ..) => {
                self.written.push(*b);
                self.buffer(*b);
            }
            StmtKind::Assign(Place::Elem(b, _), ..) => {
                self.written.push(*b);
                self.buffer(*b);
            }
            _ => {}
        }
    }
}

fn uses(program: &Program, i: Item) -> Uses<'_> {
    let mut u = Uses {
        program: Some(program),
        ..Uses::default()
    };
    match i {
        Item::Const(c) => {
            let c = &program.consts[c.0];
            u.ty(c.ty);
            c.made.iter().for_each(|e| ir::visit_expr(e, &mut u));
        }
        Item::Memory(t, form) => u.memory(t, form, None),
        Item::Load(t, form) => u.memory(t, form, Some(Item::Load)),
        Item::Store(t, form) => u.memory(t, form, Some(Item::Store)),
        Item::Struct(s) => {
            let s = &program.structs[s.0];
            s.fields.iter().for_each(|(_, t)| u.ty(*t));
        }
        Item::Func(f) => {
            let f = &program.funcs[f.0];
            f.vars.iter().for_each(|v| u.lying(v.ty, v.form));
            f.ret.into_iter().for_each(|t| u.ty(t));
            ir::visit_stmts(&f.body, &mut u);
        }
    }
    u
}

/// `name` in ASCII letters, digits and `_`, as every language takes it.
fn word(name: &str) -> String {
    // An operator or an iterator: `[Symbol.add]`.
    let name = (name
        .strip_prefix("[Symbol.")
        .and_then(|n| n.strip_suffix(']')))
    .unwrap_or(name);
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            c if c.is_ascii_alphanumeric() || c == '_' => out.push(c),
            _ => out.push('_'),
        }
    }
    if out.starts_with(|c: char| c.is_ascii_digit()) || out.is_empty() {
        out.insert(0, 'v');
    }
    // `__x` and `_` alone are nobody's.
    if out.starts_with("__") || out == "_" || KEPT_PREFIXES.iter().any(|p| out.starts_with(p)) {
        out.insert_str(0, "v_");
    }
    out
}

/// The names of `f`'s variables, no two the same: WGSL has no second variable of a name in one
/// scope, and a reader is better off without one in an inner scope, too.
pub(crate) fn var_names(f: &Func, target: &dyn Target) -> Vec<String> {
    let mut taken: FxHashSet<String> = FxHashSet::default();
    let mut out = vec![];
    for (k, v) in f.vars.iter().enumerate() {
        let mut base = word(&v.name);
        if target.reserved(&base) {
            base.push('_');
        }
        let is_param = k < f.params && v.mutable;
        let fits = |name: &str, taken: &FxHashSet<String>| {
            !taken.contains(name) && !(is_param && taken.contains(&param_symbol(name)))
        };
        let name = match fits(&base, &taken) {
            true => base,
            false => (1..)
                .map(|n| format!("{base}_{n}"))
                .find(|n| fits(n, &taken))
                .expect("ICE: there are more numbers than variables"),
        };
        if is_param {
            taken.insert(param_symbol(&name));
        }
        taken.insert(name.clone());
        out.push(name);
    }
    out
}

/// The names of the fields of `s`, no two the same.
fn field_names(s: &Struct, target: &dyn Target) -> Vec<String> {
    let mut taken: FxHashSet<String> = FxHashSet::default();
    let mut out = vec![];
    for (name, _) in &s.fields {
        let mut base = word(name);
        if target.reserved(&base) {
            base.push('_');
        }
        let name = std::iter::once(base.clone())
            .chain((1..).map(|n| format!("{base}_{n}")))
            .find(|n| !taken.contains(n))
            .expect("ICE: there are more numbers than fields");
        taken.insert(name.clone());
        out.push(name);
    }
    out
}

/// What the parameter `name` is called in the head of a function that assigns it: no language of a
/// graphics card lets it be assigned itself.
pub(crate) fn param_symbol(name: &str) -> String {
    format!("{name}_in")
}

#[cfg(test)]
mod tests {
    use super::{hash, tag, word, FNV_START};

    #[test]
    fn a_name_is_one_everywhere() {
        assert_eq!(word("speed"), "speed");
        assert_eq!(word("$el"), "_el");
        assert_eq!(word("__x"), "v___x");
        assert_eq!(word("_"), "v__");
        assert_eq!(word("gpu_block"), "v_gpu_block");
        assert_eq!(word("velt_x"), "v_velt_x");
        assert_eq!(word("[Symbol.add]"), "add");
    }

    #[test]
    fn a_tag_stands_for_its_text() {
        let of = |text: &str| tag(hash(text.as_bytes(), FNV_START), 6);
        assert_eq!(of("a"), of("a"));
        assert_ne!(of("a"), of("b"));
        assert_eq!(of("a").len(), 6);
    }
}
