//! The text form of the parts of a function, for debug dumps. Formatting may change freely but must
//! stay deterministic (used in snapshot tests).

use std::fmt;

use super::{Const, Operand, ParamAttrs, Place, Proj, Rvalue, Stmt, Ty};

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Ty::I8 => "i8",
            Ty::I16 => "i16",
            Ty::I32 => "i32",
            Ty::I64 => "i64",
            Ty::U8 => "u8",
            Ty::U16 => "u16",
            Ty::U32 => "u32",
            Ty::U64 => "u64",
            Ty::F32 => "f32",
            Ty::F64 => "f64",
            Ty::Bool => "bool",
            Ty::Ptr => "ptr",
            Ty::V128 => "v128",
            Ty::Unit => "unit",
            Ty::Agg(a) => return write!(f, "agg#{}", a.0),
        };
        f.write_str(s)
    }
}

pub(super) fn fmt_tys(tys: &[Ty]) -> String {
    tys.iter()
        .map(|t| t.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

impl fmt::Display for ParamAttrs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = vec![];
        if self.noalias {
            parts.push("noalias".to_string());
        }
        if self.readonly {
            parts.push("readonly".to_string());
        }
        if self.frozen {
            parts.push("frozen".to_string());
        }
        if self.nonnull {
            parts.push("nonnull".to_string());
        }
        if self.dereferenceable > 0 {
            parts.push(format!("dereferenceable({})", self.dereferenceable));
        }
        write!(f, "[{}]", parts.join(" "))
    }
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = format!("_{}", self.local.0);
        for p in &self.proj {
            s = match p {
                Proj::Field(n) => format!("{s}.{n}"),
                Proj::Deref(t) => format!("(*{s} as {t})"),
                Proj::Cast(a) => format!("({s} as agg#{})", a.0),
            };
        }
        f.write_str(&s)
    }
}

impl fmt::Display for Const {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Const::Int(v) => write!(f, "{v}"),
            Const::Float(v) => write!(f, "{v:?}"),
            Const::Bool(b) => write!(f, "{b}"),
            Const::Unit => f.write_str("()"),
            Const::Static(s) => write!(f, "static#{}", s.0),
            Const::Func(x) => write!(f, "fn#{}", x.0),
            Const::Extern(x) => write!(f, "extern#{}", x.0),
        }
    }
}

impl fmt::Display for Operand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Operand::Copy(p) => write!(f, "{p}"),
            Operand::Const(c @ (Const::Int(_) | Const::Float(_)), t) => write!(f, "{c}_{t}"),
            Operand::Const(c, _) => write!(f, "{c}"),
        }
    }
}

impl fmt::Display for Rvalue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Rvalue::Use(o) => write!(f, "{o}"),
            Rvalue::Unary(op, o) => write!(f, "{} {o}", format!("{op:?}").to_lowercase()),
            Rvalue::Binary(op, a, b) => write!(f, "{} {a}, {b}", format!("{op:?}").to_lowercase()),
            Rvalue::Cast(o, t) => write!(f, "cast {o} as {t}"),
            Rvalue::AddrOf(p) => write!(f, "&{p}"),
            Rvalue::Aggregate(a, ops) => {
                let ops: Vec<String> = ops.iter().map(|o| o.to_string()).collect();
                write!(f, "agg#{} {{ {} }}", a.0, ops.join(", "))
            }
            Rvalue::Intrinsic(i, ops) => {
                let ops: Vec<String> = ops.iter().map(|o| o.to_string()).collect();
                write!(f, "{}({})", i.name(), ops.join(", "))
            }
        }
    }
}

impl fmt::Display for Stmt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Stmt::Assign(p, rv) => write!(f, "{p} = {rv}"),
            Stmt::MemCopy { dst, src, size } => write!(f, "memcopy {dst}, {src}, {size}"),
            Stmt::MemCopyDyn {
                dst,
                src,
                len,
                overlapping,
            } => {
                let op = if *overlapping { "memmove" } else { "memcopy" };
                write!(f, "{op} {dst}, {src}, {len}")
            }
            Stmt::MemSet { dst, byte, len } => write!(f, "memset {dst}, {byte}, {len}"),
            Stmt::Nop => f.write_str("nop"),
        }
    }
}
