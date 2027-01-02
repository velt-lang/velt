//! Items: imports, functions, `declare function`, type aliases and variables, plus the blank-line
//! policy between top-level items. Nominal type declarations are in `decls`.

use velt_syntax::ast::{
    Augment, Decorator, FnDecl, FnSig, Import, Item, ItemKind, Namespace, PatternKind, TypeAlias,
    TypeExprKind, VarDecl, VarKind,
};

use super::lists::delimited;
use super::script::{blank_before, Top};
use super::Printer;
use crate::doc::{cat, concat, group, hardline, if_break, indent, join, line, nil, text, Doc};
use crate::source::{has_modifier, slice, string_literal};
use velt_common::Span;

/// Items of these kinds may sit on consecutive lines (a run of imports, constants, ...);
/// every other pair of top-level items is separated by a blank line.
fn compact_kind(item: &Item) -> Option<u8> {
    match &item.kind {
        ItemKind::Import(_) => Some(0),
        ItemKind::Var(_) => Some(1),
        ItemKind::TypeAlias(_) => Some(2),
        // `declare c type` lines go with the declarations that use them.
        ItemKind::ExternFn(_) => Some(3),
        ItemKind::Class(c) if c.c_type => Some(3),
        ItemKind::Function(f) if f.sig.generator.is_some() => Some(3),
        _ => None,
    }
}

/// May `item` sit on the line next to another top-level entry?
pub(super) fn is_compact(item: &Item) -> bool {
    compact_kind(item).is_some()
}

/// Is a blank line required between two consecutive top-level items?
pub(super) fn blank_between(prev: &Item, cur: &Item) -> bool {
    match (compact_kind(prev), compact_kind(cur)) {
        (Some(a), Some(b)) => a != b,
        _ => true,
    }
}

/// The decorators written on item `kind`.
fn decorators_of(kind: &ItemKind) -> &[Decorator] {
    match kind {
        ItemKind::Function(f) => &f.sig.decorators,
        ItemKind::ExternFn(s) => &s.decorators,
        ItemKind::Struct(t) | ItemKind::Class(t) => &t.decorators,
        ItemKind::Enum(e) => &e.decorators,
        _ => &[],
    }
}

/// Where what follows decorator `i` of `ds` starts: the next decorator, or after the last one the
/// first token of what it decorates (a modifier, a keyword or a name).
pub(super) fn after_decorator(src: &str, ds: &[Decorator], i: usize) -> u32 {
    match ds.get(i + 1) {
        Some(next) => next.span.lo,
        None => {
            let hi = ds[i].span.hi;
            let rest = src.get(hi as usize..).unwrap_or("");
            hi + (rest.len() - skip_comments(rest).len()) as u32
        }
    }
}

/// `src` from its first token.
fn skip_comments(mut src: &str) -> &str {
    loop {
        src = src.trim_start();
        let (close, skip) = match src.get(..2) {
            Some("//") => ("\n", 1),
            Some("/*") => ("*/", 2),
            _ => return src,
        };
        match src.find(close) {
            Some(end) => src = &src[end + skip..],
            None => return "",
        }
    }
}

impl<'a> Printer<'a> {
    pub(super) fn item(&mut self, item: &Item) -> Doc {
        let decorators = match &item.kind {
            // Those of a function with overloads go after the signatures, on the implementation.
            ItemKind::Function(f) if !f.overloads.is_empty() => nil(),
            kind => self.decorators(decorators_of(kind)),
        };
        let body = match self.default_export(item) {
            Some(doc) => doc,
            None => self.undecorated_item(item),
        };
        cat![decorators, body]
    }

    /// `@x` / `@ns.x(args)`, each on its own line. Written after `export`, they move before it:
    /// TC39 allows both places, and one form is enough. A comment after a decorator stays there:
    /// on its line, or on lines of its own before the next decorator or the declaration. One
    /// before a decorator that the item's start doesn't precede (`export /* c */ @a class C
    /// {}`) stays before it, on lines of its own.
    pub(super) fn decorators(&mut self, decorators: &[Decorator]) -> Doc {
        let mut docs = vec![];
        for (i, d) in decorators.iter().enumerate() {
            for c in self.comments.take_before(d.span.lo) {
                let start = self.keep_after(Some(&c));
                docs.push(cat![c.text, hardline(), start]);
            }
            docs.push(cat!["@", self.expr(&d.expr)]);
            let next = after_decorator(self.src, decorators, i);
            for c in self.comments.take_trailing(self.src, d.span.hi, next, true) {
                docs.push(text(format!(" {}", c.text)));
            }
            docs.push(hardline());
            for c in self.comments.take_before(next) {
                let start = self.keep_after(Some(&c));
                docs.push(cat![c.text, hardline(), start]);
            }
        }
        concat(docs)
    }

    /// An item as the AST gives it, but for its decorators.
    fn undecorated_item(&mut self, item: &Item) -> Doc {
        let export = if item.exported { "export " } else { "" };
        let body = match &item.kind {
            ItemKind::Import(import) => self.import(import, item.exported),
            ItemKind::Function(f) if f.sig.generator.is_some() => self.generated_fn(f),
            ItemKind::Function(f) => return self.fn_decl_with(f, "function ", export),
            ItemKind::Struct(decl) if decl.c_struct => self.type_decl("declare c struct ", decl),
            ItemKind::Struct(decl) => self.type_decl("struct ", decl),
            ItemKind::Class(decl) if decl.c_type => {
                cat!["declare c type ", decl.name.name.clone(), ";"]
            }
            ItemKind::Class(decl) if decl.is_abstract => self.type_decl("abstract class ", decl),
            ItemKind::Class(decl) => self.type_decl("class ", decl),
            ItemKind::Interface(decl) => self.interface(decl),
            ItemKind::Enum(decl) => self.enum_decl(decl),
            ItemKind::TypeAlias(alias) => self.type_alias(alias),
            ItemKind::Var(var) if var.c_const => cat!["declare c ", self.var_decl(var), ";"],
            ItemKind::Var(var) if var.c_global.is_some() => self.c_global(var),
            ItemKind::Var(var) => cat![self.var_decl(var), ";"],
            ItemKind::Extend(decl) => self.extend(decl),
            ItemKind::ExternFn(sig) if sig.host.is_some() => self.host_fn(sig),
            ItemKind::ExternFn(sig) if sig.c.is_some() => self.c_fn(sig),
            ItemKind::ExternFn(sig) => {
                let asyncness = match sig.is_async {
                    // Not a decorator (the check says why), but written as it was.
                    _ if sig.is_decorator && sig.is_async => "decorator async ",
                    _ if sig.is_decorator => "decorator ",
                    // `declare unsafe function` (an `@intrinsic`'s) is never async (it parses only
                    // so).
                    _ if sig.is_unsafe => "unsafe ",
                    true => "async ",
                    false => "",
                };
                let sig = self.fn_sig(sig, "function ", sig.span.hi);
                cat!["declare ", asyncness, sig, ";"]
            }
            ItemKind::Augment(a) => self.augment(a, item.span.hi),
            ItemKind::Namespace(n) => self.namespace(n, item.span.hi),
        };
        cat![export, self.declared(item), body]
    }

    /// `declare ` before an interface, a type or an enum written with it: it means the same
    /// without, so only the source says it.
    fn declared(&self, item: &Item) -> &'static str {
        let name = match &item.kind {
            ItemKind::Interface(d) => &d.name,
            ItemKind::Enum(d) => &d.name,
            ItemKind::TypeAlias(d) => &d.name,
            _ => return "",
        };
        match has_modifier(self.code, item.span.lo, name.span.lo, "declare") {
            true => "declare ",
            false => "",
        }
    }

    /// `export default …` as written (#1916): the parser gives it as a declaration that is not
    /// exported but starts at `export` (`export default function f`, its `export { f as default
    /// }` skipped by `script::entries`), a declaration named `default` (`export default
    /// function () {}`), the constant `default` (`export default expr;`) or an export list
    /// whose alias comes first (`export default x;`).
    fn default_export(&mut self, item: &Item) -> Option<Doc> {
        const KW: &str = "export default ";
        if let ItemKind::Import(i) = &item.kind {
            let [n] = i.names.as_slice() else {
                return None;
            };
            return velt_syntax::written_default(i).then(|| cat![KW, n.name.name.clone(), ";"]);
        }
        if !item.exported {
            return self
                .written_after_decorators(item)
                .then(|| match &item.kind {
                    // Each overload signature says `export default` too.
                    ItemKind::Function(f) if f.sig.generator.is_none() => {
                        self.fn_decl_with(f, "function ", KW)
                    }
                    _ => cat![KW, self.undecorated_item(item)],
                });
        }
        let mut anonymous = item.clone();
        anonymous.exported = false;
        let name = match &mut anonymous.kind {
            ItemKind::Var(v) => {
                let init = v.init.as_ref()?;
                return matches!(&v.pattern.kind, PatternKind::Ident(n) if n.name == "default")
                    .then(|| cat![KW, self.expr(init), ";"]);
            }
            ItemKind::Function(f) => &mut f.sig.name,
            ItemKind::Struct(d) | ItemKind::Class(d) => &mut d.name,
            _ => return None,
        };
        if name.name != "default" {
            return None;
        }
        name.name.clear();
        if let ItemKind::Function(f) = &mut anonymous.kind {
            f.overloads.iter_mut().for_each(|o| o.name.name.clear());
            return Some(self.fn_decl_with(f, "function ", KW));
        }
        Some(cat![KW, self.undecorated_item(&anonymous)])
    }

    /// Does the source of `item` start with `export`, after any decorators before that?
    fn written_after_decorators(&self, item: &Item) -> bool {
        let lo = decorators_of(&item.kind)
            .last()
            .map_or(item.span.lo, |d| d.span.hi.max(item.span.lo));
        let rest = slice(self.src, Span::new(item.span.file, lo, item.span.hi));
        slice(self.src, item.span).starts_with("export")
            || skip_comments(rest).starts_with("export")
    }

    /// `declare c("<library>"[, { errno: true }]) [async] function f(…): R;`.
    fn c_fn(&mut self, sig: &FnSig) -> Doc {
        let Some(c) = &sig.c else {
            return text("");
        };
        let library = text(string_literal(slice(self.src, c.span)));
        let asyncness = if sig.is_async { "async " } else { "" };
        let sig = self.fn_sig(sig, "function ", sig.span.hi);
        let options = if c.errno { ", { errno: true }" } else { "" };
        cat!["declare c(", library, options, ") ", asyncness, sig, ";"]
    }

    /// `declare c("<library>") let name: T;` (or `const`).
    fn c_global(&mut self, var: &VarDecl) -> Doc {
        let Some(c) = &var.c_global else {
            return text("");
        };
        let library = text(string_literal(slice(self.src, c.span)));
        cat!["declare c(", library, ") ", self.var_decl(var), ";"]
    }

    /// `declare host("<module>") [async] function f(…): R;` (`async` is an error, printed as
    /// written).
    fn host_fn(&mut self, sig: &FnSig) -> Doc {
        let Some(h) = &sig.host else {
            return text("");
        };
        let module = text(string_literal(slice(self.src, h.span)));
        let asyncness = if sig.is_async { "async " } else { "" };
        let sig = self.fn_sig(sig, "function ", sig.span.hi);
        cat!["declare host(", module, ") ", asyncness, sig, ";"]
    }

    /// `declare generated("<spec>") [async] function f<T>(…): R;`.
    fn generated_fn(&mut self, f: &FnDecl) -> Doc {
        let Some(g) = &f.sig.generator else {
            return text("");
        };
        let spec = text(string_literal(slice(self.src, g.span)));
        let asyncness = if f.sig.is_async { "async " } else { "" };
        let sig = self.fn_sig(&f.sig, "function ", f.sig.span.hi);
        cat!["declare generated(", spec, ") ", asyncness, sig, ";"]
    }

    /// `declare global { … }` / `declare module "…" { … }` (the item ends at `end`).
    fn augment(&mut self, a: &Augment, end: u32) -> Doc {
        let head = match &a.module {
            None => text("declare global"),
            Some((_, span)) => cat![
                "declare module ",
                text(string_literal(slice(self.src, *span)))
            ],
        };
        if a.items.is_empty() {
            return cat![head, " {}"];
        }
        self.block_items(head, &a.items, end)
    }

    /// `[declare] namespace N { … }` (the item ends at `end`).
    fn namespace(&mut self, n: &Namespace, end: u32) -> Doc {
        let declare = if n.declare { "declare " } else { "" };
        let head = cat![declare, "namespace ", n.name.name.clone()];
        if n.items.is_empty() {
            return cat![head, " {}"];
        }
        self.block_items(head, &n.items, end)
    }

    /// `head { items }`, the block ending at `end`.
    fn block_items(&mut self, head: Doc, items: &[Item], end: u32) -> Doc {
        let entries: Vec<Top> = items.iter().map(Top::Item).collect();
        let body = self.lines(
            &entries,
            end.saturating_sub(1),
            Top::range,
            blank_before,
            |p, t| match t {
                Top::Item(i) => p.item(i),
                Top::Stmt(s) => p.stmt(s),
            },
        );
        cat![head, " {", indent(cat![hardline(), body]), hardline(), "}"]
    }

    /// `import … from "…";`, or after `export`: a re-export or local export list.
    fn import(&mut self, import: &Import, exported: bool) -> Doc {
        let from = text(string_literal(slice(self.src, import.from_span)));
        let mut keyword = text(if exported { "" } else { "import " });
        let mut names = import.names.as_slice();
        // `import x from`, `import x, { y } from`, `import x, * as ns from` (#1916).
        if let (true, [first, rest @ ..]) = (import.default_import, names) {
            let local = first.alias.as_ref().unwrap_or(&first.name).name.clone();
            let types = if first.type_only { "type " } else { "" };
            if rest.is_empty() && import.namespace.is_none() {
                return cat![keyword, types, local, " from ", from, ";"];
            }
            keyword = cat![keyword, types, local, ", "];
            names = rest;
        }
        if let Some(ns) = &import.namespace {
            let types = if import.type_only { "type " } else { "" };
            return cat![
                keyword,
                types,
                "* as ",
                ns.name.clone(),
                " from ",
                from,
                ";"
            ];
        }
        if import.all {
            return cat![keyword, "* from ", from, ";"];
        }
        if import.names.is_empty() && !exported {
            return cat!["import ", from, ";"];
        }
        let all_types = !names.is_empty() && names.iter().all(|n| n.type_only);
        let all_types = all_types && !import.default_import;
        let names = self.list(
            names,
            import.from_span.lo,
            |n| (n.name.span.lo, n.alias.as_ref().unwrap_or(&n.name).span.hi),
            |_, n| {
                let modifier = if n.type_only && !all_types {
                    "type "
                } else {
                    ""
                };
                match &n.alias {
                    Some(alias) => text(format!("{modifier}{} as {}", n.name.name, alias.name)),
                    None => text(format!("{modifier}{}", n.name.name)),
                }
            },
        );
        let types = if all_types { "type " } else { "" };
        let list = cat![keyword, types, delimited("{", names, "}", true)];
        if import.from.is_empty() {
            return cat![list, ";"];
        }
        cat![list, " from ", from, ";"]
    }

    /// `type X = T;` — a union too long for one line gets one `| member` per line.
    fn type_alias(&mut self, alias: &TypeAlias) -> Doc {
        // An interface with an index signature, which the parser gives as an alias.
        let members = match &alias.ty.kind {
            TypeExprKind::IndexSig {
                fields,
                key,
                value,
                readonly,
            } => Some(super::types::index_sig_members(
                fields, key, value, *readonly,
            )),
            TypeExprKind::Callable { sigs, members } => {
                Some(super::types::callable_members(sigs, members))
            }
            _ => None,
        };
        if let Some(members) = members {
            if slice(self.src, alias.ty.span).starts_with("interface") {
                let body = self.index_sig_lines(&members, alias.ty.span.hi);
                let head = cat![
                    "interface ",
                    alias.name.name.clone(),
                    self.generic_params(&alias.generics)
                ];
                return cat![head, " ", super::decls::braced(body)];
            }
        }
        let head = cat![
            "type ",
            alias.name.name.clone(),
            self.generic_params(&alias.generics),
            " ="
        ];
        let TypeExprKind::Union(members) = &alias.ty.kind else {
            return cat![head, " ", self.ty(&alias.ty), ";"];
        };
        let docs = members.iter().map(|m| self.ty_operand(m)).collect();
        group(cat![
            head,
            indent(cat![
                line(),
                if_break("| ", ""),
                join(&cat![line(), "| "], docs)
            ]),
            ";"
        ])
    }

    /// `const pattern: T = init` without the semicolon (also used by `for` initializers).
    pub(super) fn var_decl(&mut self, var: &VarDecl) -> Doc {
        cat![self.var_keyword(var), " ", self.declarator(var)]
    }

    /// The keyword of `var`: `var` when the source has it (the AST reads `var` as `let`),
    /// also for a further declarator of a `var` (whose span starts at its pattern): the one
    /// before its comma was a `var` declarator. Decided from the declaration's own position.
    fn var_keyword(&mut self, var: &VarDecl) -> &'static str {
        if var.kind != VarKind::Let {
            return var.kind.keyword();
        }
        let written = crate::source::slice(self.code, var.span);
        let starts = |kw: &str| {
            written
                .strip_prefix(kw)
                .is_some_and(|rest| rest.starts_with(|c: char| c.is_whitespace()))
        };
        let is_var = starts("var") || (!starts("let") && self.follows_var(var.span.lo));
        if is_var {
            self.var_ends.insert(var.span.hi);
            "var"
        } else {
            "let"
        }
    }

    /// Is the declarator starting at `lo` a further declarator (after a comma) of a `var`?
    fn follows_var(&self, lo: u32) -> bool {
        let before = self.code[..lo as usize].trim_end();
        let Some(before) = before.strip_suffix(',') else {
            return false;
        };
        let prev_end = before.trim_end().len() as u32;
        self.var_ends.contains(&prev_end)
    }

    /// `pattern: T = init`: a declaration without its keyword (`for (let a = 1, b = 2; …)`).
    pub(super) fn declarator(&mut self, var: &VarDecl) -> Doc {
        let mut lhs = self.pattern(&var.pattern);
        // `let x!: T` (TypeScript's definite assignment assertion; the AST does not keep it).
        if var.ty.is_some()
            && crate::source::chars_after(self.code, var.pattern.span.hi) == (Some('!'), Some(':'))
        {
            lhs = cat![lhs, "!"];
        }
        if let Some(ty) = &var.ty {
            lhs = cat![lhs, ": ", self.ty(ty)];
        }
        match &var.init {
            Some(init) => self.assignment(lhs, " =", init),
            None => lhs,
        }
    }
}
