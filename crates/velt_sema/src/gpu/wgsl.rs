//! WGSL, the first printer.

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::ir::{
    Array, BinOp, Buffer, Builtin, Const, Expr, Func, Item, Lit, Loop, Place, Stmt, StmtKind,
    Struct, Ty, UnOp, VarId,
};
use super::names::param_symbol;
use super::target::{Names, Target, Text};

/// WGSL's keywords and the words it keeps for later (WGSL §16).
const WORDS: &[&str] = &[
    "alias",
    "break",
    "case",
    "const",
    "const_assert",
    "continue",
    "continuing",
    "default",
    "diagnostic",
    "discard",
    "else",
    "enable",
    "false",
    "fn",
    "for",
    "if",
    "let",
    "loop",
    "override",
    "requires",
    "return",
    "struct",
    "switch",
    "true",
    "var",
    "while",
    "NULL",
    "Self",
    "abstract",
    "active",
    "alignas",
    "alignof",
    "as",
    "asm",
    "asm_fragment",
    "async",
    "attribute",
    "auto",
    "await",
    "become",
    "cast",
    "catch",
    "class",
    "co_await",
    "co_return",
    "co_yield",
    "coherent",
    "column_major",
    "common",
    "compile",
    "compile_fragment",
    "concept",
    "const_cast",
    "consteval",
    "constexpr",
    "constinit",
    "crate",
    "debugger",
    "decltype",
    "delete",
    "demote",
    "demote_to_helper",
    "do",
    "dynamic_cast",
    "enum",
    "explicit",
    "export",
    "extends",
    "extern",
    "external",
    "fallthrough",
    "filter",
    "final",
    "finally",
    "friend",
    "from",
    "fxgroup",
    "get",
    "goto",
    "groupshared",
    "highp",
    "impl",
    "implements",
    "import",
    "inline",
    "instanceof",
    "interface",
    "layout",
    "lowp",
    "macro",
    "macro_rules",
    "match",
    "mediump",
    "meta",
    "mod",
    "module",
    "move",
    "mut",
    "mutable",
    "namespace",
    "new",
    "nil",
    "noexcept",
    "noinline",
    "nointerpolation",
    "non_coherent",
    "noncoherent",
    "noperspective",
    "null",
    "nullptr",
    "of",
    "operator",
    "package",
    "packoffset",
    "partition",
    "pass",
    "patch",
    "pixelfragment",
    "precise",
    "precision",
    "premerge",
    "priv",
    "protected",
    "pub",
    "public",
    "readonly",
    "ref",
    "regardless",
    "register",
    "reinterpret_cast",
    "require",
    "resource",
    "restrict",
    "self",
    "set",
    "shared",
    "sizeof",
    "smooth",
    "snorm",
    "static",
    "static_assert",
    "static_cast",
    "std",
    "subroutine",
    "super",
    "target",
    "template",
    "this",
    "thread_local",
    "throw",
    "trait",
    "try",
    "type",
    "typedef",
    "typeid",
    "typename",
    "typeof",
    "union",
    "unless",
    "unorm",
    "unsafe",
    "unsized",
    "use",
    "using",
    "varying",
    "virtual",
    "volatile",
    "wgsl",
    "where",
    "with",
    "writeonly",
    "yield",
];

/// The types and functions of the language that a printed text uses or, for `Math`, will use: a
/// variable of the name would hide it. All from the start, as a name is part of a text's tag.
const USED: &[&str] = &[
    "bitcast",
    "f32",
    "i32",
    "u32",
    "bool",
    "array",
    "arrayLength",
    "atomic",
    "atomicAdd",
    "atomicAnd",
    "atomicOr",
    "atomicSub",
    "atomicXor",
    "select",
    "abs",
    "acos",
    "acosh",
    "asin",
    "asinh",
    "atan",
    "atan2",
    "atanh",
    "ceil",
    "cos",
    "cosh",
    "exp",
    "floor",
    "log",
    "log2",
    "max",
    "min",
    "pow",
    "sign",
    "sin",
    "sinh",
    "sqrt",
    "tan",
    "tanh",
    "trunc",
    "vec2",
    "vec3",
    "vec4",
    "all",
    "cross",
    "distance",
    "dot",
    "fract",
    "length",
    "mix",
    "normalize",
    "reflect",
    "step",
];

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
        Builtin::Equal => "all",
        Builtin::Fract => "fract",
        Builtin::Length => "length",
        Builtin::Mix => "mix",
        Builtin::Normalize => "normalize",
        Builtin::Reflect => "reflect",
        Builtin::Step => "step",
    }
}

pub(crate) struct Wgsl;

impl Target for Wgsl {
    fn reserved(&self, name: &str) -> bool {
        WORDS.contains(&name) || USED.contains(&name)
    }

    fn structure(&self, s: &Struct, name: &str, fields: &[String], names: &dyn Names) -> Text {
        let mut out = Text::default();
        out.line(0, &format!("struct {name} {{"), s.span);
        for ((_, t), field) in s.fields.iter().zip(fields) {
            let t = match t {
                Ty::Vec(n) => names.item(Item::Memory(*n)),
                t => ty(*t, names),
            };
            out.line(1, &format!("{field}: {t},"), s.span);
        }
        out.line(0, "}", s.span);
        out
    }

    fn vector(&self, i: Item, n: u8, span: Span, names: &dyn Names) -> Text {
        let mut out = Text::default();
        let (name, own) = (names.item(i), ty(Ty::Vec(n), names));
        let memory = names.item(Item::Memory(n));
        let fields = &["x", "y", "z", "w"][..n.into()];
        let parts: Vec<String> = fields.iter().map(|f| format!("v.{f}")).collect();
        let parts = parts.join(", ");
        match i {
            Item::Load(_) => {
                out.line(0, &format!("fn {name}(v: {memory}) -> {own} {{"), span);
                out.line(1, &format!("return {own}({parts});"), span);
            }
            Item::Store(_) => {
                out.line(0, &format!("fn {name}(v: {own}) -> {memory} {{"), span);
                out.line(1, &format!("return {memory}({parts});"), span);
            }
            _ => {
                out.line(0, &format!("struct {name} {{"), span);
                for f in fields {
                    out.line(1, &format!("{f}: f32,"), span);
                }
            }
        }
        out.line(0, "}", span);
        out
    }

    fn constant(&self, c: &Const, name: &str) -> Text {
        let mut out = Text::default();
        let ty = number(c.ty);
        if !c.table {
            let value = c.values.first().map_or(String::new(), |v| lit(*v));
            out.line(0, &format!("const {name}: {ty} = {value};"), c.span);
            return out;
        }
        let array = format!("array<{ty}, {}>", c.values.len());
        let values: Vec<String> = c.values.iter().map(|v| lit(*v)).collect();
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
        p.out
    }
}

/// A type that is no struct and no vector.
fn number(t: Ty) -> &'static str {
    match t {
        Ty::F32 => "f32",
        Ty::I32 => "i32",
        Ty::U32 => "u32",
        Ty::Bool => "bool",
        Ty::Vec(_) | Ty::Struct(_) => "",
    }
}

fn ty(t: Ty, names: &dyn Names) -> String {
    match t {
        Ty::Struct(s) => names.item(Item::Struct(s)),
        Ty::Vec(n) => format!("vec{n}<f32>"),
        t => number(t).into(),
    }
}

fn zero(t: Ty, names: &dyn Names) -> String {
    match t {
        Ty::F32 => "0.0f".into(),
        Ty::I32 => "0i".into(),
        Ty::U32 => "0u".into(),
        Ty::Bool => "false".into(),
        Ty::Vec(_) | Ty::Struct(_) => format!("{}()", ty(t, names)),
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
        Some(StmtKind::Return(_)) => true,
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
            Expr::Elem(a, i) => format!("{}[{}]", self.array(*a), self.expr(i)),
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
            Expr::Part(x, first, count) => {
                let (first, count) = (usize::from(*first), usize::from(*count));
                format!("{}.{}", self.bracketed(x), &"xyzw"[first..first + count])
            }
            Expr::Load(n, x) => format!("{}({})", self.names.item(Item::Load(*n)), self.expr(x)),
            Expr::Store(n, x) => format!("{}({})", self.names.item(Item::Store(*n)), self.expr(x)),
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
                StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue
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
            StmtKind::Return(None) => self.out.line(depth, "return;", s.span),
            StmtKind::Return(Some(e)) => {
                let line = format!("return {};", self.expr(e));
                self.out.line(depth, &line, s.span);
            }
            StmtKind::Let(..) | StmtKind::Assign(..) | StmtKind::Call(..) => {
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
                format!("{word} {}: {}{init}", self.var(*v), ty(var.ty, self.names))
            }
            StmtKind::Assign(Place::Elem(b, i), Some(op), e) if self.atomic.contains(b) => {
                let place = format!("&{}[{}]", self.names.buffer(*b), self.expr(i));
                format!("{}({place}, {})", atomic_text(*op), self.expr(e))
            }
            StmtKind::Assign(place, op, e) => {
                let place = match place {
                    Place::Var(v) => self.var(*v).to_string(),
                    Place::Elem(b, i) => format!("{}[{}]", self.names.buffer(*b), self.expr(i)),
                };
                let op = op.map_or("", op_text);
                format!("{place} {op}= {}", self.expr(e))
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
