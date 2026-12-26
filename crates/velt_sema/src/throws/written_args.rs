//! The type arguments written at a call or a `new` (`new Map<string, Handler>([["a", async () =>
//! …]])`, `x satisfies Handler[]`), as the places a function given there is stored into
//! (`fn_flows`).

use velt_common::Span;
use velt_syntax::ast;

impl crate::body::FnCx<'_, '_> {
    /// The literals among the arguments `args` of `new C<…>(args)` hold values of the type
    /// arguments written there (`new Map<string, Handler>([["a", async () => …]])`).
    pub(crate) fn note_written_args(&mut self, class: &ast::TypeExpr, args: &[ast::Expr]) {
        let ast::TypeExprKind::Named { args: written, .. } = &class.kind else {
            return;
        };
        let (Some(first), Some(last)) = (written.first(), written.last()) else {
            return;
        };
        let range = Span {
            hi: last.span.hi,
            ..first.span
        };
        let literal = |a: &&ast::Expr| {
            matches!(
                a.kind,
                ast::ExprKind::Array(..) | ast::ExprKind::Object(..) | ast::ExprKind::Arrow { .. }
            )
        };
        let of = args.iter().filter(literal).map(|a| (a.span, range));
        self.cx.fn_sites.value_args.extend(of);
    }

    /// `[async () => …] satisfies Load[]`: stored where the type is written, as by `as`. Returns
    /// how many entries there were, to which the caller cuts them back after the call.
    pub(crate) fn note_satisfied(
        &mut self,
        callee: &ast::Expr,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
    ) -> usize {
        let noted = &mut self.cx.fn_sites.value_args;
        let before = noted.len();
        if let (ast::ExprKind::Ident(f), [t], [a]) = (&callee.kind, type_args, args) {
            if f.name == velt_common::std_hook!(satisfies) {
                noted.push((a.span, t.span));
            }
        }
        before
    }

    /// The site a function given at `arg` for parameter `p` throws into: the parameter's, or for
    /// one typed by a type argument written at the call (`x satisfies T`, `new Map<K, V>`), that.
    pub(crate) fn checked_arg_site(&self, p: &crate::defs::ParamSig, arg: Span) -> Option<Span> {
        let written = match crate::body::expr::iface_adapt::has_params(self.cx, p.ty) {
            true => self.written_arg_site(arg),
            false => None,
        };
        written.or_else(|| self.param_site(p))
    }

    /// Where the type argument that types the argument at `arg` is written, at a call that says so
    /// (`FnSites::value_args`).
    pub(crate) fn written_arg_site(&self, arg: Span) -> Option<Span> {
        let args = self.cx.fn_sites.value_args.iter().rev();
        args.into_iter().find(|(a, _)| *a == arg).map(|(_, s)| *s)
    }
}
