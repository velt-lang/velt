//! What things are called in a printed text. A function or constant is its name in Velt and a tag:
//! a hash of its text and of all the text it uses (docs/internals/design/gpu.md "Names"). So one
//! function has one name and text in every program, whatever else is in it, and two that differ
//! never meet, which lets a library put several texts into one.

use rustc_hash::{FxHashMap, FxHashSet};

use super::ir::{self, Array, Buffer, Expr, Func, FuncId, Item, Place, Program, StmtKind};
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
}

impl Names for ProgramNames {
    fn item(&self, i: Item) -> String {
        self.items.get(&i).cloned().unwrap_or_default()
    }

    fn buffer(&self, b: Buffer) -> String {
        let Some((f, params)) = self.roots.get(&b.root) else {
            return String::new();
        };
        let param = params.get(b.param as usize).map_or("", String::as_str);
        format!("{}_{param}", self.item(Item::Func(*f)))
    }
}

/// The names without tags, for the texts the tags are made of.
struct Plain<'p> {
    program: &'p Program,
    roots: &'p FxHashMap<DefId, (FuncId, Vec<String>)>,
}

impl Names for Plain<'_> {
    fn item(&self, i: Item) -> String {
        word(match i {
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
    let plain = Plain {
        program,
        roots: &roots,
    };
    let consts = (0..program.consts.len()).map(|c| Item::Const(ir::ConstId(c)));
    let funcs = (0..program.funcs.len()).map(|f| Item::Func(FuncId(f)));
    let items: Vec<Item> = consts.chain(funcs).collect();
    let texts: FxHashMap<Item, String> = (items.iter())
        .map(|&i| (i, print(program, target, i, &plain).text))
        .collect();
    let whole = |i: Item| -> String { used(program, i).iter().map(|u| &texts[u][..]).collect() };
    let described: Vec<(Item, String, String)> = (items.iter())
        .map(|&i| {
            let mut all = whole(i);
            // A helper's copy names the marked function's buffers.
            if let Some((f, _)) = buffer_root(program, i).and_then(|r| roots.get(&r)) {
                all.push_str(&whole(Item::Func(*f)));
            }
            (i, plain.item(i), all)
        })
        .collect();
    let mut len = TAG_LEN;
    loop {
        let mut texts: FxHashMap<String, &str> = FxHashMap::default();
        let mut items = FxHashMap::default();
        let mut meet = false;
        for (i, name, all) in &described {
            let tagged = format!("{name}_{}", tag(all, len));
            meet |= *texts.entry(tagged.clone()).or_insert(all) != all.as_str();
            items.insert(*i, tagged);
        }
        if !meet || len >= 2 * TAG_LEN {
            return ProgramNames { items, roots };
        }
        len += 1;
    }
}

/// `len` letters and digits that stand for `text`.
fn tag(text: &str, len: usize) -> String {
    const DIGITS: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
    // FNV-1a, with its bits mixed so that each digit depends on all of the text.
    let mut h = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    h = (h ^ (h >> 32)).wrapping_mul(0xd6e8_feb8_6659_fd93);
    h ^= h >> 32;
    (0..len)
        .map(|k| char::from(DIGITS[(h >> (5 * k)) as usize & 31]))
        .collect()
}

/// Prints item `i` with `names`.
pub(crate) fn print(program: &Program, target: &dyn Target, i: Item, names: &dyn Names) -> Text {
    match i {
        Item::Const(c) => target.constant(&program.consts[c.0], &names.item(i)),
        Item::Func(f) => {
            let f = &program.funcs[f.0];
            let vars = var_names(f, target);
            target.function(f, &names.item(i), &vars, names)
        }
    }
}

/// What `i` uses, each before what uses it, and last `i`.
pub(crate) fn used(program: &Program, i: Item) -> Vec<Item> {
    fn walk(program: &Program, i: Item, seen: &mut FxHashSet<Item>, out: &mut Vec<Item>) {
        if !seen.insert(i) {
            return;
        }
        if let Item::Func(f) = i {
            for u in uses(&program.funcs[f.0]).items {
                walk(program, u, seen, out);
            }
        }
        out.push(i);
    }
    let mut out = vec![];
    walk(program, i, &mut FxHashSet::default(), &mut out);
    out
}

/// The buffers `i`, or a function it uses, writes.
pub(crate) fn written(program: &Program, i: Item) -> FxHashSet<Buffer> {
    (used(program, i).into_iter())
        .filter_map(|u| match u {
            Item::Func(f) => Some(uses(&program.funcs[f.0]).written),
            Item::Const(_) => None,
        })
        .flatten()
        .collect()
}

/// The marked function whose buffers `i` names, or a function it uses.
fn buffer_root(program: &Program, i: Item) -> Option<DefId> {
    (used(program, i).into_iter()).find_map(|u| match u {
        Item::Func(f) => uses(&program.funcs[f.0]).buffer.map(|b| b.root),
        Item::Const(_) => None,
    })
}

#[derive(Default)]
struct Uses {
    /// In the order they are first named.
    items: Vec<Item>,
    written: Vec<Buffer>,
    buffer: Option<Buffer>,
}

impl ir::Visit for Uses {
    fn expr(&mut self, e: &Expr) {
        match e {
            Expr::Const(c) | Expr::Elem(Array::Const(c), _) => self.items.push(Item::Const(*c)),
            Expr::Call(f, _) => self.items.push(Item::Func(*f)),
            Expr::Elem(Array::Buffer(b), _) | Expr::Len(b) => self.buffer = Some(*b),
            _ => {}
        }
    }

    fn stmt(&mut self, s: &ir::Stmt) {
        match &s.kind {
            StmtKind::Call(f, _) => self.items.push(Item::Func(*f)),
            StmtKind::Assign(Place::Elem(b, _), ..) => {
                self.written.push(*b);
                self.buffer = Some(*b);
            }
            _ => {}
        }
    }
}

fn uses(f: &Func) -> Uses {
    let mut u = Uses::default();
    ir::visit_stmts(&f.body, &mut u);
    u
}

/// `name` in ASCII letters, digits and `_`, as every language takes it.
fn word(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            c if c.is_ascii_alphanumeric() || c == '_' => out.push(c),
            '$' => out.push('_'),
            c => out.push_str(&format!("u{:x}", c as u32)),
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

/// What the parameter `name` is called in the head of a function that assigns it: no language of a
/// graphics card lets it be assigned itself.
pub(crate) fn param_symbol(name: &str) -> String {
    format!("{name}_in")
}

#[cfg(test)]
mod tests {
    use super::{tag, word};

    #[test]
    fn a_name_is_one_everywhere() {
        assert_eq!(word("speed"), "speed");
        assert_eq!(word("$el"), "_el");
        assert_eq!(word("größe"), "gruf6uuuudfe".replace("uuuu", "u").as_str());
        assert_eq!(word("__x"), "v___x");
        assert_eq!(word("_"), "v__");
        assert_eq!(word("gpu_block"), "v_gpu_block");
        assert_eq!(word("velt_x"), "v_velt_x");
    }

    #[test]
    fn a_tag_stands_for_its_text() {
        assert_eq!(tag("a", 6), tag("a", 6));
        assert_ne!(tag("a", 6), tag("b", 6));
        assert_eq!(tag("a", 6).len(), 6);
    }
}
