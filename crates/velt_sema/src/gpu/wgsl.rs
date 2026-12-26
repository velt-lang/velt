//! WGSL, the first printer.

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::ir::TextureOp;
use super::ir::{
    Array, BinOp, Buffer, Builtin, Const, Expr, Form, Func, Item, Lit, Loop, Packed, Place,
    Program, Stmt, StmtKind, Struct, Ty, UnOp, VarId,
};
use super::names::param_symbol;
use super::target::{Names, Target, Text};
use super::wgsl_words::{USED, WORDS};

fn builtin(f: Builtin) -> &'static str {
    match f {
        Builtin::Abs => "abs",
        Builtin::Acos => "acos",
        Builtin::Acosh => "acosh",
        Builtin::Asin => "asin",
        Builtin::Asinh => "asinh",
        Builtin::Atan => "atan",
        Builtin::Atan2 => "atan2",
        Builtin::Atanh => "atanh",
        Builtin::Ceil => "ceil",
        Builtin::Cos => "cos",
        Builtin::Cosh => "cosh",
        Builtin::Exp => "exp",
        Builtin::Floor => "floor",
        Builtin::Log => "log",
        Builtin::Log2 => "log2",
        Builtin::Max => "max",
        Builtin::Min => "min",
        Builtin::Pow => "pow",
        Builtin::Sign => "sign",
        Builtin::Sin => "sin",
        Builtin::Sinh => "sinh",
        Builtin::Sqrt => "sqrt",
        Builtin::Tan => "tan",
        Builtin::Tanh => "tanh",
        Builtin::Trunc => "trunc",
        Builtin::Cross => "cross",
        Builtin::Distance => "distance",
        Builtin::Dot => "dot",
        Builtin::Equal | Builtin::All => "all",
        Builtin::Any => "any",
        Builtin::Fract => "fract",
        Builtin::Length => "length",
        Builtin::Clamp => "clamp",
        Builtin::Mix => "mix",
        Builtin::Smoothstep => "smoothstep",
        Builtin::Normalize => "normalize",
        Builtin::Reflect => "reflect",
        Builtin::Refract => "refract",
        Builtin::Step => "step",
        Builtin::Exp2 => "exp2",
        Builtin::InverseSqrt => "inverseSqrt",
        Builtin::RoundEven => "round",
        Builtin::ReverseBits => "reverseBits",
        Builtin::Pack(Packed::Unorm8) => "pack4x8unorm",
        Builtin::Pack(Packed::Snorm8) => "pack4x8snorm",
        Builtin::Pack(Packed::Unorm16) => "pack2x16unorm",
        Builtin::Pack(Packed::Snorm16) => "pack2x16snorm",
        Builtin::Pack(Packed::Float16) => "pack2x16float",
        Builtin::Unpack(Packed::Unorm8) => "unpack4x8unorm",
        Builtin::Unpack(Packed::Snorm8) => "unpack4x8snorm",
        Builtin::Unpack(Packed::Unorm16) => "unpack2x16unorm",
        Builtin::Unpack(Packed::Snorm16) => "unpack2x16snorm",
        Builtin::Unpack(Packed::Float16) => "unpack2x16float",
        Builtin::Transpose => "transpose",
    }
}

pub(crate) struct Wgsl {
    /// Each index that isn't known to be inside its array goes through [`CHECK`].
    pub checked: bool,
}

/// What a checked text calls for the index `i` of an array of so many elements. It notes the first
/// one outside: the item of the text and which of its checks it was (std/gpu/fault.velt finds them),
/// the index and the length; and gives the last element, so that the run goes on.
pub(super) const CHECK: &str = "\
fn velt_at(item: u32, check: u32, i: u32, length: u32) -> u32 {
  if (i < length) {
    return i;
  }
  if (atomicMax(&velt_faults[0], 1u) == 0u) {
    atomicStore(&velt_faults[1], item);
    atomicStore(&velt_faults[2], check);
    atomicStore(&velt_faults[3], i);
    atomicStore(&velt_faults[4], length);
  }
  return max(length, 1u) - 1u;
}
";

/// Stands for the item and the number of a check, which are known once the function is printed.
const PLACE: char = '\u{3}';

/// `text`, the function `name`, with its checks numbered from 0 in the order they stand.
fn numbered(text: &str, name: &str) -> String {
    let start = 0x811c_9dc5u32;
    let item = (name.bytes()).fold(start, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    let mut parts = text.split(PLACE);
    let mut out = parts.next().unwrap_or_default().to_string();
    for (k, part) in parts.enumerate() {
        out.push_str(&format!("{item}u, {k}u{part}"));
    }
    out
}

impl Target for Wgsl {
    fn reserved(&self, name: &str) -> bool {
        WORDS.contains(&name) || USED.contains(&name)
    }

    fn structure(&self, s: &Struct, name: &str, fields: &[String], names: &dyn Names) -> Text {
        let mut out = Text::default();
        out.line(0, &format!("struct {name} {{"), s.span);
        for ((_, t), field) in s.fields.iter().zip(fields) {
            out.line(1, &format!("{field}: {},", ty(*t, names)), s.span);
        }
        out.line(0, "}", s.span);
        out
    }

    fn memory(&self, i: Item, program: &Program, names: &dyn Names) -> Text {
        let (Item::Memory(t, form) | Item::Load(t, form) | Item::Store(t, form)) = i else {
            unreachable!("ICE: no form in memory")
        };
        // Each field: its name and its type.
        let part = |f: &str, t| (f.to_string(), t);
        let (span, fields): (Option<Span>, Vec<(String, Ty)>) = match t {
            Ty::Struct(s) => {
                let def = &program.structs[s.0];
                let fields = def.fields.iter().zip(0u32..);
                let fields = fields.map(|((_, t), k)| (names.field(s, k), *t));
                (Some(def.span), fields.collect())
            }
            Ty::Mat(n) => {
                let columns = ["c0", "c1", "c2", "c3"].iter().take(n.into());
                let fields = columns.map(|f| part(f, Ty::Vec(n)));
                (program.vectors.get(&t).copied(), fields.collect())
            }
            Ty::Vec(n) | Ty::Ints(n) => {
                let parts = ["x", "y", "z", "w"].iter().take(n.into());
                let number = match t {
                    Ty::Vec(_) => Ty::F32,
                    _ => Ty::I32,
                };
                let fields = parts.map(|f| part(f, number));
                (program.vectors.get(&t).copied(), fields.collect())
            }
            _ => unreachable!("ICE: a number has one form"),
        };
        let span = span.unwrap_or(Span::DUMMY);
        let mut out = Text::default();
        let (name, own) = (names.item(i), ty(t, names));
        let (lies, t_of) = (names.item(Item::Memory(t, form)), t);
        let within = |k, t| program.field_form(t_of, k, t, form);
        let values = |change: fn(Ty, Form) -> Item, v: &dyn Fn(usize, &str) -> String| -> String {
            let one = |(k, (f, t)): (usize, &(String, Ty))| {
                let text = v(k, f);
                match within(k, *t) {
                    Some(form) => format!("{}({text})", names.item(change(*t, form))),
                    None => text,
                }
            };
            let all: Vec<String> = fields.iter().enumerate().map(one).collect();
            all.join(", ")
        };
        match i {
            Item::Load(..) => {
                out.line(0, &format!("fn {name}(v: {lies}) -> {own} {{"), span);
                let values = values(Item::Load, &|_, f| format!("v.{f}"));
                out.line(1, &format!("return {own}({values});"), span);
            }
            Item::Store(..) => {
                out.line(0, &format!("fn {name}(v: {own}) -> {lies} {{"), span);
                let values = values(Item::Store, &|k, f| match t {
                    Ty::Mat(_) => format!("v[{k}]"),
                    _ => format!("v.{f}"),
                });
                out.line(1, &format!("return {lies}({values});"), span);
            }
            _ => {
                out.line(0, &format!("struct {name} {{"), span);
                for (k, (f, t)) in fields.iter().enumerate() {
                    let t = lying(*t, within(k, *t), names);
                    out.line(1, &format!("{f}: {t},"), span);
                }
            }
        }
        out.line(0, "}", span);
        out
    }

    fn constant(&self, c: &Const, name: &str, names: &dyn Names) -> Text {
        let mut out = Text::default();
        let ty = ty(c.ty, names);
        if !c.table {
            let value = c.values.first().map_or(String::new(), |v| lit(*v));
            out.line(0, &format!("const {name}: {ty} = {value};"), c.span);
            return out;
        }
        let array = array_ty(c.ty, c.len() as u32, names);
        let mut values: Vec<String> = c.values.iter().map(|v| lit(*v)).collect();
        // They name no variable.
        let p = Printer {
            checked: false,
            atomic: &FxHashSet::default(),
            f: &Func::default(),
            vars: &[],
            names,
            out: Text::default(),
        };
        values.extend(c.made.iter().map(|e| p.expr(e)));
        let line = format!("const {name}: {array} = {array}({});", values.join(", "));
        if line.len() <= 100 {
            out.line(0, &line, c.span);
            return out;
        }
        out.line(0, &format!("const {name}: {array} = {array}("), c.span);
        let mut row = String::new();
        for v in values {
            if !row.is_empty() && row.len() + v.len() > 95 {
                out.line(1, row.trim_end(), c.span);
                row.clear();
            }
            row.push_str(&v);
            row.push_str(", ");
        }
        out.line(1, row.trim_end(), c.span);
        out.line(0, ");", c.span);
        out
    }

    fn function(
        &self,
        f: &Func,
        name: &str,
        vars: &[String],
        names: &dyn Names,
        atomic: &FxHashSet<Buffer>,
    ) -> Text {
        let mut p = Printer {
            checked: self.checked,
            atomic,
            f,
            vars,
            names,
            out: Text::default(),
        };
        let params: Vec<String> = (f.vars.iter().zip(vars).take(f.params))
            .map(|(v, name)| match v.mutable {
                true => format!("{}: {}", param_symbol(name), ty(v.ty, names)),
                false => format!("{name}: {}", ty(v.ty, names)),
            })
            .collect();
        let ret = f
            .ret
            .map_or(String::new(), |t| format!("-> {} ", ty(t, names)));
        let head = format!("fn {name}({}) {ret}{{", params.join(", "));
        p.out.line(0, &head, f.span);
        for (v, name) in f.vars.iter().zip(vars).take(f.params) {
            if v.mutable {
                let line = format!("var {name}: {} = {};", ty(v.ty, names), param_symbol(name));
                p.out.line(1, &line, f.span);
            }
        }
        p.stmts(&f.body, 1);
        if let Some(t) = f.ret {
            if !returns(&f.body) {
                // Never reached, as Velt checked, but the end of a function must be a `return`.
                p.out
                    .line(1, &format!("return {};", zero(t, names)), f.span);
            }
        }
        p.out.line(0, "}", f.span);
        if self.checked {
            p.out.text = numbered(&p.out.text, name);
        }
        p.out
    }
}

/// An array of so many `t`s that a function makes.
fn array_ty(t: Ty, len: u32, names: &dyn Names) -> String {
    format!("array<{}, {len}>", ty(t, names))
}

/// The type a `t` has in memory: that of its `form`, or its own.
fn lying(t: Ty, form: Option<Form>, names: &dyn Names) -> String {
    match form {
        Some(form) => names.item(Item::Memory(t, form)),
        None => ty(t, names),
    }
}

/// A type that is no struct, vector or matrix.
fn number(t: Ty) -> &'static str {
    match t {
        Ty::F32 => "f32",
        Ty::I32 => "i32",
        Ty::U32 => "u32",
        Ty::Bool => "bool",
        Ty::Vec(_) | Ty::Ints(_) | Ty::Bools(_) | Ty::Mat(_) | Ty::Struct(_) => "",
    }
}

fn ty(t: Ty, names: &dyn Names) -> String {
    match t {
        Ty::Struct(s) => names.item(Item::Struct(s)),
        Ty::Vec(n) => format!("vec{n}<f32>"),
        Ty::Ints(n) => format!("vec{n}<i32>"),
        Ty::Bools(n) => format!("vec{n}<bool>"),
        Ty::Mat(n) => format!("mat{n}x{n}<f32>"),
        t => number(t).into(),
    }
}

fn zero(t: Ty, names: &dyn Names) -> String {
    match t {
        Ty::F32 => "0.0f".into(),
        Ty::I32 => "0i".into(),
        Ty::U32 => "0u".into(),
        Ty::Bool => "false".into(),
        Ty::Vec(_) | Ty::Ints(_) | Ty::Bools(_) | Ty::Mat(_) | Ty::Struct(_) => {
            format!("{}()", ty(t, names))
        }
    }
}

fn lit(l: Lit) -> String {
    match l {
        // The largest number: its shortest decimal text is above it, which is out of range.
        Lit::F32(x) if x.abs() == f32::MAX => {
            let sign = if x < 0.0 { "-" } else { "" };
            format!("{sign}0x1.fffffep+127f")
        }
        // The shortest text that reads back as the same number.
        Lit::F32(x) => format!("{x:?}f"),
        // The number without its sign is out of range.
        Lit::I32(i32::MIN) => "(-2147483647i - 1i)".into(),
        Lit::I32(n) => format!("{n}i"),
        Lit::U32(n) => format!("{n}u"),
        Lit::Bool(b) => b.to_string(),
    }
}

/// Does every way through `stmts` end in a `return`, as WGSL's validators see it?
fn returns(stmts: &[Stmt]) -> bool {
    match stmts.last().map(|s| &s.kind) {
        Some(StmtKind::Return(_) | StmtKind::Discard { leaves: true }) => true,
        Some(StmtKind::If(_, a, b)) => returns(a) && returns(b),
        Some(StmtKind::Switch(_, cases, other)) => {
            returns(other) && cases.iter().all(|c| returns(&c.body)) && !breaks(stmts)
        }
        _ => false,
    }
}

/// Does a `break` of `stmts` leave the switch they are?
fn breaks(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        StmtKind::Break => true,
        StmtKind::If(_, a, b) => breaks(a) || breaks(b),
        StmtKind::Switch(_, cases, other) => breaks(other) || cases.iter().any(|c| breaks(&c.body)),
        _ => false,
    })
}

fn op_text(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Rem => "%",
        BinOp::Eq => "==",
        BinOp::NotEq => "!=",
        BinOp::Lt => "<",
        BinOp::LtEq => "<=",
        BinOp::Gt => ">",
        BinOp::GtEq => ">=",
        BinOp::BitAnd => "&",
        BinOp::BitOr => "|",
        BinOp::BitXor => "^",
        BinOp::Shl => "<<",
        BinOp::Shr => ">>",
        BinOp::And => "&&",
        BinOp::Or => "||",
    }
}

/// The function that does `op=` with an atomic number, whose own value is dropped.
fn atomic_text(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "atomicAdd",
        BinOp::Sub => "atomicSub",
        BinOp::BitAnd => "atomicAnd",
        BinOp::BitOr => "atomicOr",
        BinOp::BitXor => "atomicXor",
        _ => panic!("ICE: an atomic number has no `{}=`", op_text(op)),
    }
}

/// How tightly the operators bind that WGSL lets stand beside each other without brackets.
fn binds(op: BinOp) -> Option<u8> {
    match op {
        BinOp::Add | BinOp::Sub => Some(1),
        BinOp::Mul | BinOp::Div | BinOp::Rem => Some(2),
        _ => None,
    }
}

/// May `a op b op c` stand without brackets?
fn chains(op: BinOp) -> bool {
    matches!(
        op,
        BinOp::And | BinOp::Or | BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor
    )
}

struct Printer<'p> {
    checked: bool,
    f: &'p Func,
    vars: &'p [String],
    names: &'p dyn Names,
    atomic: &'p FxHashSet<Buffer>,
    out: Text,
}

impl Printer<'_> {
    fn var(&self, v: VarId) -> &str {
        &self.vars[v.0]
    }

    fn array(&self, a: Array) -> String {
        match a {
            Array::Buffer(b) => self.names.buffer(b),
            Array::Const(c) => self.names.item(Item::Const(c)),
            Array::Local(v) => self.var(v).to_string(),
        }
    }

    /// The parts of a list in brackets. A `<` in one and a `>` in a later one read as a template's
    /// (`f(a < b, c > d)` begins with `a<b, c>`), so a `<` before the last part has its own brackets.
    fn list<'e>(&self, xs: impl IntoIterator<Item = &'e Expr>) -> String {
        let mut out = String::new();
        let mut xs = xs.into_iter().peekable();
        while let Some(x) = xs.next() {
            let text = self.expr(x);
            let last = xs.peek().is_none();
            match matches!(x, Expr::Binary(BinOp::Lt, ..)) && !last {
                true => out.push_str(&format!("({text})")),
                false => out.push_str(&text),
            }
            if !last {
                out.push_str(", ");
            }
        }
        out
    }

    fn expr(&self, e: &Expr) -> String {
        match e {
            Expr::Lit(l) => lit(*l),
            Expr::Const(c) => self.names.item(Item::Const(*c)),
            Expr::Var(v) => self.var(*v).to_string(),
            Expr::Elem(a, i) => self.item_at(*a, i),
            Expr::AtomicAdd(b, xs) => {
                let place = self.item_at(Array::Buffer(*b), &xs[0]);
                format!("atomicAdd(&{place}, {})", self.expr(&xs[1]))
            }
            Expr::Len(b) => format!("arrayLength(&{})", self.names.buffer(*b)),
            Expr::Unary(op, x) => {
                let op = match op {
                    UnOp::Neg => "-",
                    UnOp::Not => "!",
                    UnOp::BitNot => "~",
                };
                let text = self.expr(x);
                // `--x` is a word of its own.
                match matches!(**x, Expr::Binary(..) | Expr::Unary(..)) || text.starts_with('-') {
                    true => format!("{op}({text})"),
                    false => format!("{op}{text}"),
                }
            }
            Expr::Binary(op, a, b) => {
                let (a, b) = (self.side(*op, a, false), self.side(*op, b, true));
                format!("{a} {} {b}", op_text(*op))
            }
            Expr::Convert(t, x) => format!("{}({})", number(*t), self.expr(x)),
            Expr::Bits(t, x) => format!("bitcast<{}>({})", number(*t), self.expr(x)),
            Expr::Make(s, xs) => {
                format!("{}({})", self.names.item(Item::Struct(*s)), self.list(xs))
            }
            Expr::Vec(n, xs) => format!("vec{n}<f32>({})", self.list(xs)),
            Expr::List(t, xs) => {
                let ty = array_ty(*t, xs.len() as u32, self.names);
                format!("{ty}({})", self.list(xs))
            }
            Expr::Bools(n, xs) => format!("vec{n}<bool>({})", self.list(xs)),
            Expr::Ints(n, xs) => format!("vec{n}<i32>({})", self.list(xs)),
            Expr::Texture(op, texture, sampler, xs) => {
                let named = std::iter::once(texture).chain(sampler);
                let mut args: Vec<String> = named.map(|b| self.names.buffer(*b)).collect();
                args.extend((!xs.is_empty()).then(|| self.list(xs)));
                let args = args.join(", ");
                match op {
                    TextureOp::Sample => format!("textureSample({args})"),
                    TextureOp::SampleLevel => format!("textureSampleLevel({args})"),
                    TextureOp::Compare => format!("textureSampleCompareLevel({args})"),
                    TextureOp::Load | TextureOp::LoadDepth => format!("textureLoad({args})"),
                    // It gives `u32`s.
                    TextureOp::Size => format!("vec2<i32>(textureDimensions({args}))"),
                    TextureOp::Samples => format!("i32(textureNumSamples({args}))"),
                    TextureOp::Layers => format!("i32(textureNumLayers({args}))"),
                }
            }
            Expr::Mat(n, xs) => format!("mat{n}x{n}<f32>({})", self.list(xs)),
            Expr::Column(x, k) => format!("{}[{k}]", self.bracketed(x)),
            Expr::Part(x, first, count) => {
                let (first, count) = (usize::from(*first), usize::from(*count));
                format!("{}.{}", self.bracketed(x), &"xyzw"[first..first + count])
            }
            Expr::Nth(xs) => format!("{}[{}]", self.bracketed(&xs[0]), self.expr(&xs[1])),
            Expr::Load(t, form, x) => {
                format!(
                    "{}({})",
                    self.names.item(Item::Load(*t, *form)),
                    self.expr(x)
                )
            }
            Expr::Store(t, form, x) => {
                format!(
                    "{}({})",
                    self.names.item(Item::Store(*t, *form)),
                    self.expr(x)
                )
            }
            Expr::Field(x, s, k) => format!("{}.{}", self.expr(x), self.names.field(*s, *k)),
            Expr::Select(xs) => {
                let [cond, then, els] = &**xs;
                format!("select({})", self.list([els, then, cond]))
            }
            Expr::Builtin(Builtin::Equal, xs) => {
                let [a, b] = &xs[..] else {
                    unreachable!("ICE: two vectors are compared")
                };
                let (a, b) = (
                    self.side(BinOp::Eq, a, false),
                    self.side(BinOp::Eq, b, true),
                );
                format!("all({a} == {b})")
            }
            Expr::Builtin(f, xs) => {
                let f = builtin(*f);
                format!("{f}({})", self.list(xs))
            }
            Expr::Call(f, xs) => format!("{}({})", self.names.item(Item::Func(*f)), self.list(xs)),
        }
    }

    /// The element of `a` at `i`.
    fn item_at(&self, a: Array, i: &Expr) -> String {
        let (array, index) = (self.array(a), self.expr(i));
        // One written out in an array whose length is known was checked while compiling.
        let length = match a {
            _ if !self.checked => None,
            Array::Buffer(_) => Some(format!("arrayLength(&{array})")),
            _ if matches!(i, Expr::Lit(_)) => None,
            Array::Const(c) => self.names.table(c).map(|n| format!("{n}u")),
            Array::Local(v) => self.f.vars[v.0].len.map(|n| format!("{n}u")),
        };
        match length {
            Some(n) => format!("{array}[velt_at({PLACE}, bitcast<u32>({index}), {n})]"),
            None => format!("{array}[{index}]"),
        }
    }

    /// What a `.` may follow.
    fn bracketed(&self, e: &Expr) -> String {
        match e {
            Expr::Binary(..) | Expr::Unary(..) => format!("({})", self.expr(e)),
            _ => self.expr(e),
        }
    }

    /// An operand of `op`, in brackets where it needs them.
    fn side(&self, op: BinOp, e: &Expr, right: bool) -> String {
        let text = self.expr(e);
        let bare = match e {
            Expr::Binary(inner, ..) => match (binds(op), binds(*inner)) {
                (Some(o), Some(i)) => i > o || (i == o && !right),
                (None, Some(_)) => op.compares(),
                _ => op == *inner && chains(op) && !right,
            },
            _ => true,
        };
        match bare {
            true => text,
            false => format!("({text})"),
        }
    }

    fn stmts(&mut self, stmts: &[Stmt], depth: usize) {
        for s in stmts {
            self.stmt(s, depth);
            // What follows is never run, and some validators refuse it.
            if matches!(
                s.kind,
                StmtKind::Return(_)
                    | StmtKind::Discard { leaves: true }
                    | StmtKind::Break
                    | StmtKind::Continue
            ) {
                break;
            }
        }
    }

    fn stmt(&mut self, s: &Stmt, depth: usize) {
        match &s.kind {
            StmtKind::If(..) => self.if_stmt(s, depth, "if"),
            StmtKind::Loop(l) => self.loop_stmt(l, depth, s.span),
            StmtKind::Switch(x, cases, other) => {
                let head = format!("switch ({}) {{", self.expr(x));
                self.out.line(depth, &head, s.span);
                for c in cases {
                    let values: Vec<String> = c.values.iter().map(|v| lit(*v)).collect();
                    let head = format!("case {}: {{", values.join(", "));
                    self.out.line(depth + 1, &head, c.span);
                    self.case_body(&c.body, depth + 2);
                    self.out.line(depth + 1, "}", c.span);
                }
                self.out.line(depth + 1, "default: {", s.span);
                self.case_body(other, depth + 2);
                self.out.line(depth + 1, "}", s.span);
                self.out.line(depth, "}", s.span);
            }
            StmtKind::Break => self.out.line(depth, "break;", s.span),
            StmtKind::Continue => self.out.line(depth, "continue;", s.span),
            StmtKind::Discard { leaves } => {
                self.out.line(depth, "discard;", s.span);
                if let (true, Some(t)) = (*leaves, self.f.ret) {
                    let line = format!("return {};", zero(t, self.names));
                    self.out.line(depth, &line, s.span);
                }
            }
            StmtKind::Return(None) => self.out.line(depth, "return;", s.span),
            StmtKind::Return(Some(e)) => {
                let line = format!("return {};", self.expr(e));
                self.out.line(depth, &line, s.span);
            }
            StmtKind::Let(..)
            | StmtKind::Assign(..)
            | StmtKind::StoreTexel(..)
            | StmtKind::Call(..) => {
                let line = format!("{};", self.simple(s));
                self.out.line(depth, &line, s.span);
            }
        }
    }

    /// A `case` ends by itself.
    fn case_body(&mut self, body: &[Stmt], depth: usize) {
        let body = match body.split_last() {
            Some((last, rest)) if matches!(last.kind, StmtKind::Break) => rest,
            _ => body,
        };
        self.stmts(body, depth);
    }

    /// A statement of one line, without its `;`: what the head of a `for` may hold.
    fn simple(&self, s: &Stmt) -> String {
        match &s.kind {
            StmtKind::Let(v, init) => {
                let var = &self.f.vars[v.0];
                let word = if var.mutable { "var" } else { "let" };
                let init = init.as_ref().map(|e| format!(" = {}", self.expr(e)));
                let init = init.unwrap_or_default();
                let ty = match var.len {
                    Some(n) => array_ty(var.ty, n, self.names),
                    None => lying(var.ty, var.form, self.names),
                };
                format!("{word} {}: {ty}{init}", self.var(*v))
            }
            StmtKind::Assign(Place::Elem(b, i), Some(op), e) if self.atomic.contains(b) => {
                let place = format!("&{}", self.item_at(Array::Buffer(*b), i));
                format!("{}({place}, {})", atomic_text(*op), self.expr(e))
            }
            StmtKind::Assign(place, op, e) => {
                let place = match place {
                    Place::Var(v) => self.var(*v).to_string(),
                    Place::Elem(b, i) => self.item_at(Array::Buffer(*b), i),
                    Place::Item(v, i) => self.item_at(Array::Local(*v), i),
                };
                let op = op.map_or("", op_text);
                format!("{place} {op}= {}", self.expr(e))
            }
            StmtKind::StoreTexel(texture, at, layer, color) => {
                let texture = self.names.buffer(*texture);
                let args = std::iter::once(at).chain(layer).chain([color]);
                format!("textureStore({texture}, {})", self.list(args))
            }
            StmtKind::Call(f, xs) => {
                format!("{}({})", self.names.item(Item::Func(*f)), self.list(xs))
            }
            _ => String::new(),
        }
    }

    fn if_stmt(&mut self, s: &Stmt, depth: usize, word: &str) {
        let StmtKind::If(cond, then, els) = &s.kind else {
            return;
        };
        let head = format!("{word} ({}) {{", self.expr(cond));
        match word {
            // `} else if (…) {` goes on with the line of the `}`.
            "if" => self.out.line(depth, &head, s.span),
            _ => self.out.line(depth, &format!("}} {head}"), s.span),
        }
        self.stmts(then, depth + 1);
        match &els[..] {
            [] => self.out.line(depth, "}", s.span),
            [inner] if matches!(inner.kind, StmtKind::If(..)) => {
                self.if_stmt(inner, depth, "else if");
            }
            _ => {
                self.out.line(depth, "} else {", s.span);
                self.stmts(els, depth + 1);
                self.out.line(depth, "}", s.span);
            }
        }
    }

    fn loop_stmt(&mut self, l: &Loop, depth: usize, span: Span) {
        let one_line = |s: &Stmt| matches!(s.kind, StmtKind::Assign(..) | StmtKind::Call(..));
        let plain = l.before.is_empty() && l.again.is_none();
        let head = match (&l.cond, &l.step[..]) {
            (Some(c), []) if plain && l.init.is_none() => {
                Some(format!("while ({}) {{", self.expr(c)))
            }
            (Some(c), [step]) if plain && one_line(step) => {
                let init = l.init.as_ref().map_or(String::new(), |s| self.simple(s));
                let (cond, step) = (self.expr(c), self.simple(step));
                Some(format!("for ({init}; {cond}; {step}) {{"))
            }
            _ => None,
        };
        if let Some(head) = head {
            self.out.line(depth, &head, span);
            self.stmts(&l.body, depth + 1);
            self.out.line(depth, "}", span);
            return;
        }
        // The variables of a function have different names, so one of a `for` may stand before it.
        if let Some(init) = &l.init {
            self.stmt(init, depth);
        }
        self.out.line(depth, "loop {", span);
        self.stmts(&l.before, depth + 1);
        if let Some(c) = &l.cond {
            let cond = Expr::Unary(UnOp::Not, Box::new(c.clone()));
            self.out
                .line(depth + 1, &format!("if ({}) {{", self.expr(&cond)), span);
            self.out.line(depth + 2, "break;", span);
            self.out.line(depth + 1, "}", span);
        }
        self.stmts(&l.body, depth + 1);
        if !l.step.is_empty() || l.again.is_some() {
            self.out.line(depth + 1, "continuing {", span);
            self.stmts(&l.step, depth + 2);
            if let Some(c) = &l.again {
                let cond = Expr::Unary(UnOp::Not, Box::new(c.clone()));
                self.out
                    .line(depth + 2, &format!("break if {};", self.expr(&cond)), span);
            }
            self.out.line(depth + 1, "}", span);
        }
        self.out.line(depth, "}", span);
    }
}
