//! Expression dispatch and the simple forms (unary, update, ternary, assignment, casts,
//! parentheses). Operators live in `binary`, calls in `call`/`chain`, literals in `literals`.
//! Parentheses are printed exactly where the AST has `Paren` nodes, so precedence is unchanged.

use velt_syntax::ast::{BinaryOp, Expr, ExprKind, UnaryOp, UpdateOp};

use super::call::member_suffix;
use super::func::breaks_itself;
use super::Printer;
use crate::doc::{cat, group, indent, keep_end, line, softline, text, unsafe_block, Doc};
use crate::source::slice;

impl<'a> Printer<'a> {
    /// An expression, preceded by the comments before it.
    pub(super) fn expr(&mut self, e: &Expr) -> Doc {
        self.with_leading(e.span.lo, |p| p.expr_kind(e))
    }

    /// Like [`Printer::expr`], but a binary chain is not indented after its first operand (the
    /// context already indents or brackets it: conditions, assignment right-hand sides...).
    pub(super) fn expr_no_indent(&mut self, e: &Expr) -> Doc {
        match &e.kind {
            ExprKind::Binary { .. } => self.with_leading(e.span.lo, |p| p.binary(e, false)),
            _ => self.expr(e),
        }
    }

    fn expr_kind(&mut self, e: &Expr) -> Doc {
        match &e.kind {
            ExprKind::Lit(lit) => self.lit(lit, e.span),
            ExprKind::Template { .. } => {
                self.comments.skip_until(e.span.hi);
                let end = self.keep_until(e.span.lo, e.span.hi);
                cat![end, text(slice(self.src, e.span))]
            }
            ExprKind::Ident(id) => text(id.name.clone()),
            // `new.target`, which the parser gives as `this.constructor`.
            ExprKind::This if slice(self.src, e.span) == "new" => "new".into(),
            ExprKind::This => "this".into(),
            ExprKind::Super => "super".into(),
            ExprKind::Unary { op, expr } => self.unary(*op, expr),
            ExprKind::Binary { .. } => self.binary(e, true),
            ExprKind::Assign { op, target, value } => {
                self.note_rest_targets(target);
                let op = match op {
                    Some(op) => format!(" {}=", binary_op(*op)),
                    None => " =".to_string(),
                };
                let target = self.expr(target);
                self.assignment(target, &op, value)
            }
            ExprKind::Update { op, prefix, target } => {
                let op = update_op(*op);
                let target = self.expr(target);
                if *prefix {
                    cat![op, target]
                } else {
                    cat![target, op]
                }
            }
            ExprKind::Cond { cond, then, els } => self.conditional(cond, then, els),
            // `e satisfies T`, which the parser writes as a call of the hook `satisfies`.
            ExprKind::Call {
                callee,
                type_args,
                args,
                ..
            } if self.is_satisfies(callee) && type_args.len() == 1 && args.len() == 1 => {
                let inner = self.expr(&args[0]);
                cat![inner, " satisfies ", self.ty_cast(&type_args[0])]
            }
            ExprKind::Call {
                callee,
                type_args,
                args,
                optional,
            } => self.call(e, callee, type_args, args, *optional),
            // A regular expression literal (parsed as `new RegExp(…)`) is kept as written.
            ExprKind::New { .. } if crate::source::slice(self.src, e.span).starts_with('/') => {
                text(crate::source::slice(self.src, e.span).to_string())
            }
            ExprKind::New { class, args } => {
                let class = self.ty(class);
                cat!["new ", class, self.args(args, e.span.hi)]
            }
            ExprKind::Member {
                object,
                prop,
                optional,
            } => {
                let object = self.expr(object);
                cat![object, member_suffix(self.src, prop, *optional)]
            }
            ExprKind::Index {
                object,
                index,
                more,
                optional,
            } => {
                let object = self.expr(object);
                cat![object, self.index_suffix(index, more, *optional)]
            }
            ExprKind::Arrow {
                type_params,
                params,
                ret,
                throws,
                body,
                is_async,
            } => {
                // A function expression (`function name(x) { … }`), which the parser gives as
                // an arrow whose span starts at `function` (or `async function`).
                let head = self.fn_expr_head(e.span);
                self.arrow(
                    type_params,
                    params,
                    (ret.as_deref(), throws.as_deref()),
                    body,
                    *is_async,
                    head,
                )
            }
            ExprKind::Function(f) => self.fn_decl(f, "function "),
            ExprKind::Array(elems) => self.array(elems, e.span.hi),
            // Not made by the parse `velt fmt` uses (`parse_file_unpacked`); as the `Array`.
            ExprKind::NumArray(n) => self.array(&n.exprs(e.span.file), e.span.hi),
            ExprKind::Object(props) => self.object(props, e.span.hi),
            ExprKind::StructLit { name, props } => self.struct_lit(name, props, e.span.hi),
            ExprKind::Spread(inner) => cat!["...", self.expr(inner)],
            ExprKind::Await(inner) => cat!["await ", self.expr(inner)],
            ExprKind::Yield { arg, delegate } => {
                let kw = if *delegate { "yield*" } else { "yield" };
                match arg {
                    Some(a) => cat![kw, " ", self.expr_on_same_line(a)],
                    None => text(kw),
                }
            }
            ExprKind::Cast { expr, ty } => {
                let inner = self.expr(expr);
                cat![inner, " as ", self.ty_cast(ty)]
            }
            ExprKind::InstanceOf { expr, ty } => {
                let inner = self.expr(expr);
                cat![inner, " instanceof ", self.ty(ty)]
            }
            ExprKind::Paren(inner) => self.paren(inner),
            ExprKind::Comma(items) => self.comma(items),
            ExprKind::NonNull(inner) => cat![self.expr(inner), "!"],
            ExprKind::Unsafe(inner) if self.kept_lines.iter().any(|l| l.last == e.span.lo) => {
                cat![keep_end(), unsafe_block(self.expr(inner))]
            }
            ExprKind::Unsafe(inner) => group(cat!["unsafe { ", self.expr(inner), " }"]),
            ExprKind::Jsx(el) => self.jsx_with_comments(el),
        }
    }

    fn unary(&mut self, op: UnaryOp, inner: &Expr) -> Doc {
        let (op, sign) = match op {
            UnaryOp::Neg => ("-", Some('-')),
            UnaryOp::Plus => ("+", Some('+')),
            UnaryOp::Not => ("!", None),
            UnaryOp::BitNot => ("~", None),
            UnaryOp::TypeOf => ("typeof ", None),
            UnaryOp::Delete => ("delete ", None),
            UnaryOp::Void => ("void ", None),
        };
        // `- -x` must not become the decrement `--x`.
        let space = if sign.is_some() && leading_sign(inner) == sign {
            " "
        } else {
            ""
        };
        cat![op, space, self.expr(inner)]
    }

    fn conditional(&mut self, cond: &Expr, then: &Expr, els: &Expr) -> Doc {
        if super::jsx::is_jsx_conditional(cond, then, els) {
            return self.jsx_conditional(cond, then, els);
        }
        let cond = self.expr(cond);
        let then = self.expr(then);
        let els = self.expr(els);
        group(cat![
            cond,
            indent(cat![line(), "? ", then, line(), ": ", els])
        ])
    }

    /// `a, b, c`, one operand per line when they do not fit.
    fn comma(&mut self, items: &[Expr]) -> Doc {
        let mut doc = super::nil();
        for (i, item) in items.iter().enumerate() {
            let item = self.expr(item);
            doc = match i {
                0 => item,
                _ => cat![doc, ",", line(), item],
            };
        }
        group(doc)
    }

    fn paren(&mut self, inner: &Expr) -> Doc {
        match inner.kind {
            ExprKind::Binary { .. }
            | ExprKind::Cond { .. }
            | ExprKind::Assign { .. }
            | ExprKind::Comma(_) => {
                let inner = self.expr_no_indent(inner);
                group(cat!["(", indent(cat![softline(), inner]), softline(), ")"])
            }
            _ if self.starts_kept_line(inner.span.lo) => group(cat![
                "(",
                indent(cat![softline(), self.expr(inner)]),
                softline(),
                ")"
            ]),
            _ => cat!["(", self.expr(inner), ")"],
        }
    }

    /// `lhs op value` (assignments, initializers, defaults, properties; `op` carries its own
    /// leading space, e.g. `" ="` or `":"`): the value starts on the same line when it breaks
    /// well by itself, else it moves to an indented next line when too long.
    pub(super) fn assignment(&mut self, lhs: Doc, op: &str, value: &Expr) -> Doc {
        if super::jsx::is_jsx_layout(value) {
            let value = self.expr_on_same_line(value);
            return group(cat![lhs, op.to_string(), " ", value]);
        }
        if breaks_itself(value) && !self.starts_kept_line(value.span.lo) {
            let value = self.expr(value);
            return group(cat![lhs, op.to_string(), " ", value]);
        }
        let value = self.expr_no_indent(value);
        group(cat![
            lhs,
            op.to_string(),
            group(indent(cat![line(), value]))
        ])
    }
}

/// The sign a printed expression starts with, if any (follows the leftmost operand).
fn leading_sign(mut e: &Expr) -> Option<char> {
    loop {
        e = match &e.kind {
            ExprKind::Unary {
                op: UnaryOp::Neg, ..
            } => return Some('-'),
            ExprKind::Unary {
                op: UnaryOp::Plus, ..
            } => return Some('+'),
            ExprKind::Update {
                op, prefix: true, ..
            } => return Some(if *op == UpdateOp::Dec { '-' } else { '+' }),
            ExprKind::Binary { lhs: first, .. }
            | ExprKind::Assign { target: first, .. }
            | ExprKind::Cond { cond: first, .. }
            | ExprKind::Call { callee: first, .. }
            | ExprKind::Member { object: first, .. }
            | ExprKind::Index { object: first, .. }
            | ExprKind::Cast { expr: first, .. }
            | ExprKind::InstanceOf { expr: first, .. }
            | ExprKind::Update { target: first, .. } => first,
            _ => return None,
        };
    }
}

impl Printer<'_> {
    /// For an arrow written as a function expression (its source at `span` starts with
    /// `function` or `async function`): `function name` or `function ` (anonymous), which goes
    /// before its type parameters and parameters.
    fn fn_expr_head(&self, span: velt_common::Span) -> Option<Doc> {
        let src = slice(self.code, span);
        let rest = src.strip_prefix("async").map_or(src, str::trim_start);
        let rest = rest.strip_prefix("function")?;
        if !rest.starts_with(|c: char| c.is_whitespace() || c == '(' || c == '<') {
            return None;
        }
        let rest = rest.trim_start();
        let name: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
            .collect();
        Some(match name.is_empty() {
            true => text("function "),
            false => text(format!("function {name}")),
        })
    }

    /// Is `callee` the hook `satisfies` of a `satisfies` operator? No source can write its
    /// qualified name.
    pub(super) fn is_satisfies(&self, callee: &Expr) -> bool {
        matches!(&callee.kind, ExprKind::Ident(id) if id.name == velt_common::std_hook!(satisfies))
    }
}

fn update_op(op: UpdateOp) -> &'static str {
    match op {
        UpdateOp::Inc => "++",
        UpdateOp::Dec => "--",
    }
}

/// Spelling of a binary operator (`==`/`!=`; `binary` restores `===`/`!==` from the source).
pub(super) fn binary_op(op: BinaryOp) -> &'static str {
    use BinaryOp::*;
    match op {
        Add => "+",
        Sub => "-",
        Mul => "*",
        Div => "/",
        Rem => "%",
        Pow => "**",
        Eq => "==",
        NotEq => "!=",
        StrictEq => "===",
        StrictNotEq => "!==",
        Lt => "<",
        LtEq => "<=",
        Gt => ">",
        GtEq => ">=",
        And => "&&",
        Or => "||",
        Nullish => "??",
        BitAnd => "&",
        BitOr => "|",
        BitXor => "^",
        Shl => "<<",
        Shr => ">>",
        UShr => ">>>",
        In => "in",
    }
}
