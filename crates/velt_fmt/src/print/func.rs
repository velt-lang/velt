//! Functions: declarations and signatures (shared by methods and `declare function`), parameter
//! lists, generic parameter lists and arrow functions.

use velt_syntax::ast::{
    is_method_this, ArrowBody, ArrowParam, Decorator, Expr, FnDecl, FnSig, GenericParam, Ident,
    Param, Pattern, TypeExpr,
};

use super::lists::delimited;
use super::Printer;
use crate::doc::{cat, concat, group, hardline, indent, join, line, nil, text, Doc};

impl<'a> Printer<'a> {
    /// `[async ]<keyword>name<T>(params): R [throws E] { body }` (`keyword` is `function ` or
    /// empty).
    pub(super) fn fn_decl(&mut self, f: &FnDecl, keyword: &str) -> Doc {
        self.fn_decl_with(f, keyword, "")
    }

    /// [`fn_decl`](Self::fn_decl) after `mods` (`export `, `static `, ...), which its overload
    /// signatures (`FnDecl::overloads`, each on a line of its own before it) repeat.
    pub(super) fn fn_decl_with(&mut self, f: &FnDecl, keyword: &str, mods: &str) -> Doc {
        // Those of a function without overloads are printed by `item`, before its `export`.
        let decorators: &[Decorator] = match f.overloads.is_empty() {
            true => &[],
            false => &f.sig.decorators,
        };
        self.fn_decl_mods(f, keyword, mods, true, decorators)
    }

    /// [`fn_decl_with`](Self::fn_decl_with), printing `unsafe` itself (`own_unsafe`) or not (a
    /// method's `mods` hold it, before `get` / `set`). `decorators` go on the implementation:
    /// TypeScript refuses a decorator on a method's overload signature (TS1249), and a function's
    /// go the same way.
    pub(super) fn fn_decl_mods(
        &mut self,
        f: &FnDecl,
        keyword: &str,
        mods: &str,
        own_unsafe: bool,
        decorators: &[Decorator],
    ) -> Doc {
        let mut out = vec![];
        // Written on the first signature, they take the comments after them along (`@a // c`),
        // which would otherwise go to that signature.
        let on_first = (decorators.last().zip(f.overloads.first()))
            .is_some_and(|(d, o)| d.span.hi <= o.name.span.lo);
        let mut early = on_first.then(|| self.decorators(decorators));
        for (k, o) in f.overloads.iter().enumerate() {
            let sig = self.fn_sig(o, keyword, o.span.hi);
            let asyncness = fn_mods(o, own_unsafe);
            out.push(cat![mods.to_string(), asyncness, sig, ";"]);
            // Comments after a signature: on its line, then on lines of their own.
            let next = f.overloads.get(k + 1).unwrap_or(&f.sig).span.lo;
            for c in self.comments.take_trailing(self.src, o.span.hi, next, true) {
                out.push(text(format!(" {}", c.text)));
            }
            out.push(hardline());
            for c in self.comments.take_before(next) {
                let start = self.keep_after(Some(&c));
                out.push(cat![c.text, hardline(), start]);
            }
        }
        let decorators = match early.take() {
            Some(doc) => doc,
            None => self.decorators(decorators),
        };
        let asyncness = fn_mods(&f.sig, own_unsafe);
        let sig = self.fn_sig(&f.sig, keyword, f.body.span.lo);
        out.push(cat![
            decorators,
            mods.to_string(),
            asyncness,
            sig,
            " ",
            self.block(&f.body)
        ]);
        concat(out)
    }

    /// Signature without modifiers; `end` bounds the parameter list's comments.
    pub(super) fn fn_sig(&mut self, sig: &FnSig, keyword: &str, end: u32) -> Doc {
        let generics = self.generic_params(&sig.generics);
        let params_end = sig
            .ret
            .as_ref()
            .or(sig.throws.as_ref())
            .map_or(end, |r| r.span.lo);
        let params = self.params(&sig.params, params_end);
        let ret = self.return_type(sig.ret.as_ref());
        let throws = self.throws_clause(sig.throws.as_ref());
        // `function* name` / `*name` for generators.
        let keyword = match (sig.is_generator, keyword) {
            (false, k) => k.to_string(),
            (true, "") => "*".to_string(),
            (true, k) => format!("{}* ", k.trim_end()),
        };
        group(cat![
            self.keep_until(sig.name.span.lo, sig.name.span.lo + 1),
            keyword,
            self.prop_key(&sig.name),
            generics,
            params,
            ret,
            throws
        ])
    }

    fn return_type(&mut self, ret: Option<&TypeExpr>) -> Doc {
        match ret {
            Some(ty) => cat![": ", self.ty(ty)],
            None => nil(),
        }
    }

    /// ` throws E`, or nothing.
    pub(super) fn throws_clause(&mut self, throws: Option<&TypeExpr>) -> Doc {
        match throws {
            Some(ty) => cat![" throws ", self.ty(ty)],
            None => nil(),
        }
    }

    fn params(&mut self, params: &[Param], end: u32) -> Doc {
        // An object-literal method's `this`, which the parser adds (`METHOD_THIS`).
        let params = match params.first() {
            Some(p) if is_method_this(&p.name) => &params[1..],
            _ => params,
        };
        let mut list = self.list(
            params,
            end,
            |p| (p.span.lo, p.span.hi),
            |p, param| {
                // Decorators come first, then parameter property modifiers
                // (`private readonly x`), which precede the name. A comment after a decorator
                // stays after it.
                let mut decorators = vec![];
                for (i, d) in param.decorators.iter().enumerate() {
                    decorators.push(cat!["@", p.expr(&d.expr), " "]);
                    let next = super::items::after_decorator(p.src, &param.decorators, i);
                    for c in p.comments.take_before(next) {
                        decorators.push(match c.needs_newline() {
                            true => cat![c.text, hardline()],
                            false => cat![c.text, " "],
                        });
                    }
                }
                let decorators = concat(decorators);
                let mods = crate::source::slice(p.src, param.span);
                let mods_lo = param.decorators.last().map_or(param.span.lo, |d| d.span.hi);
                let mods = modifiers(
                    mods.get(
                        (mods_lo - param.span.lo) as usize
                            ..(param.name.span.lo - param.span.lo) as usize,
                    )
                    .unwrap_or(""),
                );
                let mods = cat![decorators, mods];
                let name = p.param_binding(&param.name, param.pattern.as_ref());
                if param.optional {
                    return cat![mods, name, "?: ", p.ty_optional(&param.ty)];
                }
                if param.rest {
                    return cat![mods, "...", name, ": ", p.ty(&param.ty)];
                }
                // `status = 302`: the type comes from the default (it has the default's span);
                // `set x(v)`: from the getter (it has the name's).
                let inferred = param.ty.span == param.name.span
                    || (param.default.as_ref()).is_some_and(|d| d.span == param.ty.span);
                // A default the function applies itself has the parser's `| undefined`
                // (zero-width), which `ty_optional` leaves out.
                let mut doc = if inferred {
                    cat![mods, name]
                } else if param.default.is_some() {
                    cat![mods, name, ": ", p.ty_optional(&param.ty)]
                } else {
                    cat![mods, name, ": ", p.ty(&param.ty)]
                };
                if let Some(default) = &param.default {
                    doc = cat![doc, " = ", p.expr(default)];
                }
                doc
            },
        );
        list.ends_in_rest = params.last().is_some_and(|p| p.rest);
        delimited("(", list, ")", false)
    }

    /// A parameter's name, or the pattern it destructures.
    fn param_binding(&mut self, name: &Ident, pattern: Option<&Pattern>) -> Doc {
        match pattern {
            Some(q) => self.pattern(q),
            None => text(name.name.clone()),
        }
    }

    /// `<T, U extends A & B, E = never>`, or nothing.
    pub(super) fn generic_params(&mut self, generics: &[GenericParam]) -> Doc {
        if generics.is_empty() {
            return nil();
        }
        let docs = generics
            .iter()
            .map(|g| {
                // `<const T>` (the AST does not keep the `const`).
                let name = match crate::source::word_before(self.src, g.name.span.lo) {
                    Some("const") => format!("const {}", g.name.name),
                    _ => g.name.name.clone(),
                };
                let head = if g.bounds.is_empty() {
                    text(name)
                } else {
                    let bounds = g.bounds.iter().map(|b| self.ty_no_union(b)).collect();
                    cat![name, " extends ", join(&text(" & "), bounds)]
                };
                match &g.default {
                    Some(d) => cat![head, " = ", self.ty(d)],
                    None => head,
                }
            })
            .collect();
        cat!["<", join(&text(", "), docs), ">"]
    }

    /// `[async ][<T>](params)[: R [throws E]] => body`. `<T,>` (the `.tsx` spelling) is printed
    /// as `<T>`: the parser tells a generic arrow from a JSX element.
    pub(super) fn arrow(
        &mut self,
        type_params: &[GenericParam],
        params: &[ArrowParam],
        (ret, throws): (Option<&TypeExpr>, Option<&TypeExpr>),
        body: &ArrowBody,
        is_async: bool,
        method: Option<Doc>,
    ) -> Doc {
        let body_lo = match body {
            ArrowBody::Block(b) => b.span.lo,
            ArrowBody::Expr(e) => e.span.lo,
        };
        // An object-literal method's `this`, which the parser adds (`METHOD_THIS`).
        let params = match params.first() {
            Some(p) if is_method_this(&p.name) => &params[1..],
            _ => params,
        };
        let mut list = self.list(
            params,
            ret.map_or_else(|| self.arrow_params_end(body, body_lo), |r| r.span.lo),
            |p| {
                let hi = p.ty.as_ref().map_or(p.name.span.hi, |t| t.span.hi);
                let hi = p.default.as_ref().map_or(hi, |d| d.span.hi.max(hi));
                let hi = p.pattern.as_ref().map_or(hi, |q| q.span.hi.max(hi));
                (p.name.span.lo, hi)
            },
            |p, param| {
                let name = p.param_binding(&param.name, param.pattern.as_ref());
                if param.optional {
                    let ty = match &param.ty {
                        Some(ty) => cat![": ", p.ty_optional(ty)],
                        None => nil(),
                    };
                    return cat![name, "?", ty];
                }
                let dots = if param.rest { "..." } else { "" };
                // A default the arrow applies itself has the parser's `| undefined` (zero-width).
                // `(a: number, b = a)`: `b`'s type comes from its default, whose span it has.
                let default_span = param.default.as_ref().map(|d| d.span);
                let written = (param.ty.as_ref()).filter(|t| Some(t.span) != default_span);
                let ty = match written {
                    Some(ty) if param.default.is_some() => cat![": ", p.ty_optional(ty)],
                    Some(ty) => cat![": ", p.ty(ty)],
                    None => nil(),
                };
                let default = match &param.default {
                    Some(d) => cat![" = ", p.expr(d)],
                    None => nil(),
                };
                let default = if param.rest { nil() } else { default };
                cat![dots, name, ty, default]
            },
        );
        list.ends_in_rest = params.last().is_some_and(|p| p.rest);
        let asyncness = if is_async { "async " } else { "" };
        let type_params = self.generic_params(type_params);
        let ret = match ret {
            // `(): ((string[]) => void) => body`: without them the first `=>` is the arrow's.
            Some(ty) if method.is_none() && self.ends_in_unnamed_params(ty) => {
                cat![": (", self.ty(ty), ")"]
            }
            ret => self.return_type(ret),
        };
        let throws = self.throws_clause(throws);
        // An object-literal method `name(params) { body }` (parsed as `name: (params) => {}`).
        if let (Some(name), ArrowBody::Block(b)) = (method, body) {
            let head = cat![
                asyncness,
                name,
                type_params,
                delimited("(", list, ")", false),
                ret,
                throws
            ];
            return cat![head, " ", self.block(b)];
        }
        let head = cat![
            asyncness,
            type_params,
            delimited("(", list, ")", false),
            ret,
            throws,
            " =>"
        ];
        match body {
            ArrowBody::Block(b) => cat![head, " ", self.block(b)],
            ArrowBody::Expr(e) => self.body_after(head, e),
        }
    }

    /// Where the comments of an arrow's parameters end when it has no return type: at its body,
    /// but at `=>` when the body has a safety comment, which stays right above it.
    fn arrow_params_end(&self, body: &ArrowBody, body_lo: u32) -> u32 {
        if !matches!(body, ArrowBody::Expr(_)) || !self.starts_kept_line(body_lo) {
            return body_lo;
        }
        let mut before = self.src.get(..body_lo as usize).unwrap_or("");
        while let Some(at) = before.rfind("=>") {
            if !self.comments.covers(at as u32) {
                return at as u32;
            }
            before = &before[..at];
        }
        body_lo
    }

    /// `head body` where `body` is an expression after `=>`: on the same line if it breaks
    /// nicely by itself (calls, literals, blocks...), else indented on the next line when long.
    pub(super) fn body_after(&mut self, head: Doc, body: &Expr) -> Doc {
        if super::jsx::is_jsx_layout(body) {
            return cat![head, " ", self.expr_jsx_parens(body)];
        }
        if breaks_itself(body) && !self.starts_kept_line(body.span.lo) {
            return cat![head, " ", self.expr(body)];
        }
        group(cat![head, indent(cat![line(), self.expr_no_indent(body)])])
    }
}

/// Expressions whose own layout breaks well (after an opening bracket), so they can start on
/// the line of the `=`/`=>` in front of them.
pub(super) fn breaks_itself(e: &Expr) -> bool {
    use velt_syntax::ast::ExprKind::*;
    match &e.kind {
        Call { .. } | New { .. } | Object(_) | StructLit { .. } | Array(_) | Arrow { .. } => true,
        Function(_) => true,
        Template { .. } => true,
        Await(inner) | Paren(inner) => breaks_itself(inner),
        // `chain.last()[0]`, `chain.last()!`: the call breaks.
        Index { object: inner, .. } | NonNull(inner) => {
            matches!(inner.kind, Call { .. }) && breaks_itself(inner)
        }
        _ => false,
    }
}

/// The modifiers in `src`, the source between a parameter's decorators and its name, each followed
/// by a space. Comments there stay out: the parameter list prints them itself.
fn modifiers(mut src: &str) -> String {
    let mut out = String::new();
    loop {
        src = src.trim_start();
        if let Some(rest) = src.strip_prefix("//") {
            src = rest.split_once('\n').map_or("", |(_, after)| after);
        } else if let Some(rest) = src.strip_prefix("/*") {
            src = rest.split_once("*/").map_or("", |(_, after)| after);
        } else if src.is_empty() {
            return out;
        } else {
            let end = src
                .find(|c: char| c.is_whitespace() || c == '/')
                .unwrap_or(src.len());
            // At least one character, whatever comes first, so this always ends.
            let end = end.max(src.chars().next().map_or(1, char::len_utf8));
            let (word, rest) = src.split_at(end);
            src = rest;
            if word != "..." {
                out.push_str(word);
                out.push(' ');
            }
        }
    }
}

/// The modifiers a function's signature puts before its keyword: `unsafe ` (when `own_unsafe`),
/// `async `, both (`unsafe async `) or none.
fn fn_mods(sig: &FnSig, own_unsafe: bool) -> &'static str {
    match (sig.is_unsafe && own_unsafe, sig.is_async) {
        (true, true) => "unsafe async ",
        (true, false) => "unsafe ",
        (false, true) => "async ",
        (false, false) => "",
    }
}
