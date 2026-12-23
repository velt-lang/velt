//! Calls of a value of type `any` in the flow graph (`f(x)`, `o.m(x)`): what runs isn't known, so
//! each argument gets a node of its own ([`Node::UntypedArg`]), taken as stored like any unknown
//! callee's; one that a function the callee may be lets cross crosses
//! (`super::super::untyped_calls`, #4696).

use velt_common::Span;

use crate::hir::{Expr, ExprKind as E, Intrinsic, Lit};

use super::{Node, To, Walk, STORED};

/// A call of a value of type `any`.
#[derive(Clone)]
pub(in crate::ownership::local_async) struct UntypedCall {
    /// The node of the value called, or of the receiver of a method call.
    pub callee: usize,
    /// The name of the method called (`o.m(x)`), where it is known.
    pub name: Option<String>,
    /// A method of the value is called (`o.m(x)`, `o[k](x)`, a setter), not the value itself.
    pub method: bool,
    /// The argument nodes.
    pub args: Vec<usize>,
    /// The arguments are one `any[]` (a call with a spread): any of them may be at any position.
    pub spread: bool,
    pub span: Span,
    /// The call is in a library (std or a package the program depends on).
    pub library: bool,
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    UntypedCall { callee, name, method, args, spread, span, library, }
}

/// How many operands of intrinsic `i`, a call of an `any`, come before the call's arguments (the
/// callee or receiver, the method's name, the text a `TypeError` names it with).
pub(super) fn fixed_args(i: Intrinsic) -> Option<usize> {
    match i {
        Intrinsic::AnyApply => Some(2),
        Intrinsic::AnyCall | Intrinsic::AnyApplyThis => Some(3),
        _ => None,
    }
}

impl Walk<'_, '_> {
    /// The call `e` of an `any`: operands `args`, the first `fixed` of them not arguments.
    pub(super) fn untyped_call(
        &mut self,
        e: &Expr,
        i: Intrinsic,
        args: &[Expr],
        fixed: usize,
        to: To,
    ) {
        let by_name = matches!(i, Intrinsic::AnyCall);
        let call = self.g.untyped_calls.len() as u32;
        let (head, rest) = args.split_at(fixed.min(args.len()));
        // Its nested calls are numbered after it.
        let name = match (fixed, head.get(1).map(|k| &k.kind)) {
            (3, Some(E::Lit(Lit::Str(s)))) if by_name => Some(s.to_string()),
            _ => None,
        };
        self.g.untyped_calls.push(UntypedCall {
            name,
            method: by_name,
            callee: 0,
            args: vec![],
            spread: matches!(rest, [a] if matches!(self.cx.ty.kind(a.ty), crate::hir::TyKind::Array(_))),
            span: e.span,
            library: self.library,
        });
        for (i, a) in head.iter().enumerate() {
            if i == 0 {
                let n = self.g.node(Node::UntypedCallee(call), a.ty);
                self.value(a, To::Node(n, None));
                // Called here: nowhere the graph follows on.
                self.g.held.escapes.push(n);
                self.g.untyped_calls[call as usize].callee = n;
            } else {
                self.value(a, To::Drop);
            }
        }
        let mut nodes = vec![];
        for (i, a) in rest.iter().enumerate() {
            let n = self.g.node(Node::UntypedArg(call, i as u32), a.ty);
            self.value(a, To::Node(n, None));
            self.g.seeds.push((n, STORED, None));
            nodes.push(n);
        }
        self.g.untyped_calls[call as usize].args = nodes;
        self.unknown(e, to);
    }
}
