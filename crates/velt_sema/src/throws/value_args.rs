//! Where the parameters of a function value called are written.

use velt_common::Span;
use velt_syntax::ast;

impl crate::body::FnCx<'_, '_> {
    /// A call through function value `f` with `args` is checked: where each argument's
    /// parameter type is written, when `f` is read from a site (`arg_site`). Returns how many
    /// entries were added, which the caller removes after the call.
    pub(crate) fn note_value_args(&mut self, f: &crate::hir::Expr, args: &[ast::Expr]) -> usize {
        // After a spread, an argument's position is not its parameter's (`expand_spreads`).
        if args
            .iter()
            .any(|a| matches!(a.kind, ast::ExprKind::Spread(_)))
        {
            return 0;
        }
        let Some(site) = self.site_of_value(f).or_else(|| self.elem_fn_site(f)) else {
            return self.note_closure_args(f, args);
        };
        let Some(written) = self.cx.fn_sites.param_types.get(&site) else {
            return 0;
        };
        let pairs: Vec<(Span, Span)> = (args.iter().zip(written.iter().copied()))
            .map(|(a, w)| (a.span, w))
            .collect();
        let n = pairs.len();
        self.cx.fn_sites.value_args.extend(pairs);
        n
    }

    /// The site of the function type of `f`, an element read by index from an array of
    /// functions in a variable, a field or a constant whose type is written (`routes[0]`).
    fn elem_fn_site(&self, f: &crate::hir::Expr) -> Option<Span> {
        use crate::hir::ExprKind as H;
        let mut base = f;
        while let H::Index { base: b, .. } = &base.kind {
            base = b;
        }
        if std::ptr::eq(base, f) {
            return None;
        }
        let range = match &base.kind {
            H::Local(l, _) => self.cx.written_range(self.f.locals.get(l.0 as usize)?.span),
            H::Global(d) => match self.cx.info.get(d.0 as usize)? {
                crate::defs::DefInfo::Global(g) => {
                    (self.cx.written_range(g.span)).or(g.src.ann.map(|t| t.span))
                }
                _ => None,
            },
            _ => None,
        }?;
        // `Handler[]` with `type Handler = …`: the site is in the body of the alias used there.
        self.cx.site_in(range, f.ty).or_else(|| {
            let uses = self.cx.fn_sites.alias_written.iter();
            (uses.filter(|(u, _)| u.file == range.file && u.lo >= range.lo && u.hi <= range.hi))
                .find_map(|(_, body)| self.cx.site_in(*body, f.ty))
        })
    }
}
