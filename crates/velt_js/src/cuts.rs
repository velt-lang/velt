//! What of a module's text goes, and what is written anew: found on the syntax tree, with the
//! few signs the tree has no place for (`:`, `?`, a modifier) read forward from a place it has.

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};
use velt_syntax::ast::{self, ExprKind as E, ItemKind};
use velt_syntax::visit::{walk_expr, walk_module, walk_pattern, Visit};

use crate::enums::Enums;
use crate::map::string;
use crate::{scan, used, Imported};

/// One place of the text that isn't copied.
#[derive(Debug)]
pub(crate) struct Edit<'a> {
    pub lo: u32,
    pub hi: u32,
    pub what: What<'a>,
}

#[derive(Debug)]
pub(crate) enum What<'a> {
    /// White space in its place, so that what follows keeps its line and column.
    Blank,
    /// The same with a sign first (`;` where the next line would join the one before).
    First(char),
    /// The same with a sign last (the `)` of a list of parameters, on the line of its `=>`).
    Last(char),
    /// Other text, that stands for what is at the place given.
    Text(String, u32),
    /// The specifier of an import.
    Specifier(&'a str),
    Enum(EnumText<'a>),
    Tsx(&'a ast::JsxElement),
}

#[derive(Debug)]
pub(crate) struct EnumText<'a> {
    pub decl: &'a ast::EnumDecl,
    /// Which of its members are texts.
    pub texts: Vec<bool>,
    /// `export var`, `let`, or nothing for more members of an enum declared before.
    pub head: &'static str,
}

pub(crate) struct Cuts<'a> {
    src: &'a str,
    /// By place, an outer one before those in it, which it hides.
    pub edits: Vec<Edit<'a>>,
    pub imports: Vec<Imported>,
    errors: Vec<Diagnostic>,
    enums: Enums<'a>,
    /// The enums of the module itself, by name, met so far.
    declared: FxHashSet<&'a str>,
    /// Where the module's own items start: what else there is stands in a block.
    items: FxHashSet<u32>,
}

const MODIFIERS: [&str; 7] = [
    "private",
    "public",
    "protected",
    "readonly",
    "override",
    "abstract",
    "declare",
];

pub(crate) fn of<'a>(module: &'a ast::Module, src: &'a str) -> Result<Cuts<'a>, Vec<Diagnostic>> {
    let mut cuts = Cuts {
        src,
        edits: vec![],
        imports: vec![],
        errors: vec![],
        enums: Enums::new(module),
        declared: FxHashSet::default(),
        items: module.items.iter().map(|i| i.span.lo).collect(),
    };
    walk_module(module, &mut cuts);
    if !cuts.errors.is_empty() {
        return Err(cuts.errors);
    }
    cuts.ambient(module);
    used::imports(module, &mut cuts);
    // Text put in at a place comes before what goes from there.
    cuts.edits
        .sort_by_key(|e| (e.lo, e.hi > e.lo, std::cmp::Reverse(e.hi)));
    Ok(cuts)
}

/// A list of parameters and what follows it, from the tree.
struct List {
    /// Where the function starts, or its list: no `(` or `<` that isn't the list's comes first.
    from: u32,
    /// Where the first parameter starts and the last one ends.
    params: Option<(u32, u32)>,
    /// The end of the written result type.
    ret: Option<u32>,
}

impl<'a> Cuts<'a> {
    pub fn src(&self) -> &'a str {
        self.src
    }

    pub fn put(&mut self, lo: u32, hi: u32, what: What<'a>) {
        self.edits.push(Edit { lo, hi, what });
    }

    pub fn cut(&mut self, lo: u32, hi: u32) {
        if lo < hi {
            self.put(lo, hi, What::Blank);
        }
    }

    /// A whole statement or member goes. Without a `;` in its place, a line after it that starts
    /// with one of these signs would go on with the line before it.
    pub fn cut_whole(&mut self, s: Span) {
        let next = self.src[scan::skip(self.src, s.hi) as usize..]
            .chars()
            .next();
        let joins = next.is_some_and(|c| "([`+-/*".contains(c));
        let what = if joins { What::First(';') } else { What::Blank };
        self.put(s.lo, s.hi, what);
    }

    /// The end of a value from which a type is taken: after a type, a line that starts with a
    /// bracket is a statement of its own; after a value it would go on with it.
    fn cut_after_value(&mut self, lo: u32, hi: u32) {
        let next = scan::skip(self.src, hi) as usize;
        let apart = self.src[hi as usize..next].contains('\n')
            && self.src[next..].starts_with(['(', '[', '`']);
        let what = if apart { What::First(';') } else { What::Blank };
        self.put(lo, hi, what);
    }

    /// Does a name stand in the text where the tree has a literal?
    fn is_defined(&self, s: Span) -> bool {
        const WORDS: [&str; 4] = ["true", "false", "null", "undefined"];
        let text = &self.src[s.lo as usize..s.hi as usize];
        text.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '$')
            && text.chars().all(scan::is_word)
            && !WORDS.contains(&text)
    }

    fn error(&mut self, what: &str, span: Span) {
        let message = format!("{what} has no form in JavaScript");
        self.errors.push(Diagnostic::error(message, span));
    }

    /// What may follow a name being declared: `?` or `!`, and `: T`, whose end the tree knows.
    fn annotation(&mut self, name_end: u32, type_end: Option<u32>) {
        let from = scan::skip(self.src, name_end);
        let mut end = from;
        if self.src[from as usize..].starts_with(['?', '!']) {
            end += 1;
        }
        if let (Some(colon), Some(hi)) = (scan::next(self.src, end, ":"), type_end) {
            end = hi.max(colon);
        }
        self.cut(from, end);
    }

    /// `<…>`, if it comes next.
    fn angle(&mut self, at: u32) {
        if let Some(end) = scan::list_end(self.src, at, '<', '>') {
            self.cut(scan::skip(self.src, at), end);
        }
    }

    /// The type arguments of a class named as a value: `new Map<K, V>()`, `extends Base<T>`.
    fn class(&mut self, t: &ast::TypeExpr) {
        if let ast::TypeExprKind::Named { path, args } = &t.kind {
            if let (Some(last), false) = (path.last(), args.is_empty()) {
                self.angle(last.span.hi);
            }
        }
    }

    /// The words before the name of a declaration that are TypeScript's.
    fn modifiers(&mut self, from: u32, name: u32) -> bool {
        let (mut at, mut found) = (from, false);
        while let Some((lo, word)) = scan::word(self.src, at) {
            if lo >= name || matches!(word, "class" | "constructor") {
                break;
            }
            at = lo + word.len() as u32;
            if MODIFIERS.contains(&word) {
                self.cut(lo, at);
                found = true;
            }
        }
        found
    }

    fn list(&mut self, list: &List) {
        let src = self.src;
        let Some(open) = scan::find(src, list.from, &['(', '<']) else {
            return;
        };
        // `x => …` has none.
        if list.params.is_some_and(|(lo, _)| lo < open) {
            return;
        }
        let mut open = open;
        if src[open as usize..].starts_with('<') {
            let from = open;
            let Some(paren) = scan::list_end(src, from, '<', '>').and_then(|end| {
                let paren = scan::skip(src, end);
                src[paren as usize..].starts_with('(').then_some(paren)
            }) else {
                return;
            };
            open = paren;
            // `async <\nT>(x) => …`, `return <\nT>(x) => …`: the list stays on its line.
            if src[from as usize..open as usize].contains('\n') {
                self.put(from, open + 1, What::First('('));
            } else {
                self.cut(from, open);
            }
        }
        let mut last = open + 1;
        if let Some((lo, "this")) = scan::word(src, last) {
            let Some(end) = scan::find(src, lo, &[',', ')']) else {
                return;
            };
            last = end + u32::from(src[end as usize..].starts_with(','));
            self.cut(lo, last);
        }
        last = list.params.map_or(last, |(_, hi)| hi.max(last));
        let Some(close) = scan::find(src, last, &[')']) else {
            return;
        };
        let Some(end) = list.ret else { return };
        let from = scan::skip(src, close + 1);
        if end <= from {
            return;
        }
        // JavaScript takes no line break between `)` and `=>`.
        if src[close as usize..end as usize].contains('\n') && scan::next(src, end, "=>").is_some()
        {
            self.put(close, end, What::Last(')'));
        } else {
            self.cut(from, end);
        }
    }

    fn sig(&mut self, s: &'a ast::FnSig) {
        if s.is_unsafe {
            self.error("an `unsafe` function", s.name.span);
        }
        self.decorators(&s.decorators);
        let mut params: Option<(u32, u32)> = None;
        for p in &s.params {
            self.decorators(&p.decorators);
            let name = p.pattern.as_ref().map_or(p.name.span, |x| x.span);
            if name.lo == name.hi {
                continue; // The `this` the parser adds.
            }
            self.annotation(name.hi, Some(p.ty.span.hi));
            if let Some(x) = &p.pattern {
                walk_pattern(x, self);
            }
            let default = p.default.as_ref().map_or(0, |d| d.span.hi);
            let end = name.hi.max(p.ty.span.hi).max(default);
            params = Some((params.map_or(name.lo, |x| x.0), end));
        }
        self.list(&List {
            from: s.span.lo,
            params,
            ret: result_end(s.ret.as_ref(), s.throws.as_deref()),
        });
    }

    fn arrow(&mut self, e: &'a ast::Expr) {
        let E::Arrow {
            params,
            ret,
            throws,
            body,
            ..
        } = &e.kind
        else {
            return;
        };
        // A class expression: the class in it says it all.
        if matches!(body, ast::ArrowBody::Block(b) if b.span == e.span) {
            return;
        }
        let mut around: Option<(u32, u32)> = None;
        for p in params.iter() {
            let name = p.pattern.as_ref().map_or(p.name.span, |x| x.span);
            if name.lo == name.hi {
                continue; // The `this` the parser adds.
            }
            let ty = p.ty.as_ref().map(|t| t.span.hi);
            self.annotation(name.hi, ty);
            if let Some(x) = &p.pattern {
                walk_pattern(x, self);
            }
            if let Some(d) = &p.default {
                walk_expr(d, self);
            }
            let default = p.default.as_ref().map_or(0, |d| d.span.hi);
            let end = name.hi.max(ty.unwrap_or(0)).max(default);
            around = Some((around.map_or(name.lo, |x| x.0), end));
        }
        self.list(&List {
            from: e.span.lo,
            params: around,
            ret: result_end(ret.as_deref(), throws.as_deref()),
        });
    }

    fn decorators(&mut self, ds: &[ast::Decorator]) {
        for d in ds {
            self.error("a decorator", d.span);
        }
    }

    /// The end of `class A`, or of `class` for one without a name (`const A = class<T> {}`).
    fn class_name_end(&self, mut at: u32) -> Option<u32> {
        let mut after_class = false;
        loop {
            let Some((lo, word)) = scan::word(self.src, at) else {
                let next = scan::next(self.src, at, "=").filter(|_| !after_class);
                at = match next {
                    Some(end) => end,
                    None => return after_class.then_some(at),
                };
                continue;
            };
            if after_class && matches!(word, "extends" | "implements") {
                return Some(at);
            }
            at = lo + word.len() as u32;
            if after_class {
                return Some(at);
            }
            after_class = word == "class";
        }
    }

    fn type_decl(&mut self, item: Span, t: &'a ast::TypeDecl) {
        self.decorators(&t.decorators);
        self.modifiers(item.lo, t.name.span.lo);
        let mut end = self.class_name_end(item.lo).unwrap_or(t.name.span.hi);
        if !t.generics.is_empty() {
            self.angle(end);
            end = scan::list_end(self.src, end, '<', '>').unwrap_or(end);
        }
        if let Some(x) = &t.extends {
            self.class(x);
            end = x.span.hi;
        }
        if let (Some(last), Some((lo, "implements"))) =
            (t.implements.last(), scan::word(self.src, end))
        {
            self.cut(lo, last.span.hi);
            end = last.span.hi;
        }
        let ctor = t.constructor.as_ref();
        let open = scan::find(self.src, end, &['{']);
        self.param_props(open, ctor);
        if let (Some(open), Some(c), true) =
            (open, ctor, t.ctor_visibility != ast::CtorVisibility::Public)
        {
            // `private` is no part of its place in the tree: it stands after the member before.
            let fields = t.fields.iter().map(|f| f.span.hi);
            let methods = t
                .methods
                .iter()
                .map(|m| m.decl.body.span.hi.max(m.decl.sig.span.hi));
            let ends = fields.chain(methods).filter(|hi| *hi <= c.sig.span.lo);
            let from = scan::next_all(self.src, ends.max().unwrap_or(open + 1), ";");
            self.modifiers(from, c.body.span.lo);
        }
        for f in &t.fields {
            self.decorators(&f.decorators);
            // The constructor's list declares it.
            if ctor.is_some_and(|c| c.sig.span.lo <= f.span.lo && f.span.hi <= c.sig.span.hi) {
                continue;
            }
            if f.declared_only {
                self.cut_whole(f.span);
                continue;
            }
            self.modifiers(f.span.lo, f.name.span.lo);
            // `[key]`.
            let end = scan::next(self.src, f.name.span.hi, "]").unwrap_or(f.name.span.hi);
            self.annotation(end, Some(f.ty.span.hi));
            // `get: string`, then a line with `x() {}`: without the type that is a getter.
            if f.default.is_none() && matches!(f.name.name.as_str(), "get" | "set" | "static") {
                if let Some(e) = self.edits.last_mut().filter(|e| e.lo >= end) {
                    e.what = What::First(';');
                }
            }
        }
        for m in &t.methods {
            let sig = &m.decl.sig;
            m.decl.overloads.iter().for_each(|o| self.cut_whole(o.span));
            if m.is_abstract {
                self.cut_whole(sig.span);
            } else {
                self.modifiers(sig.span.lo, sig.name.span.lo);
                // `m?() {}`.
                let name = sig.name.span.hi;
                let name = scan::next(self.src, name, "]").unwrap_or(name);
                if let Some(end) = scan::next(self.src, name, "?") {
                    self.cut(end - 1, end);
                }
            }
        }
    }

    /// `constructor(private readonly id: number)`: a field, and its value stored first, or right
    /// after the call of `super`.
    fn param_props(&mut self, body: Option<u32>, ctor: Option<&'a ast::FnDecl>) {
        let (Some(open), Some(c)) = (body, ctor) else {
            return;
        };
        let (mut fields, mut stores, mut first) = (String::new(), String::new(), None);
        for p in &c.sig.params {
            if self.modifiers(p.span.lo, p.name.span.lo) {
                let name = &p.name.name;
                fields += &format!(" {name};");
                stores += &format!(" this.{name} = {name};");
                first.get_or_insert(p.name.span.lo);
            }
        }
        let Some(first) = first else { return };
        self.put(open + 1, open + 1, What::Text(fields, first));
        let sup = c.body.stmts.iter().find(|s| {
            matches!(&s.kind, ast::StmtKind::Expr(e) if matches!(&e.kind,
                E::Call { callee, .. } if matches!(callee.kind, E::Super)))
        });
        let at = sup.map_or(c.body.span.lo + 1, |s| s.span.hi);
        if !self.src[..at as usize].ends_with([';', '{']) {
            stores.insert(0, ';');
        }
        self.put(at, at, What::Text(stores, first));
    }

    fn enumeration(&mut self, item: &ast::Item, e: &'a ast::EnumDecl) {
        self.decorators(&e.decorators);
        let texts = self.enums.add(e);
        // In a block an enum is the block's.
        let own = self.items.contains(&item.span.lo);
        let head = match (own, item.exported) {
            (true, _) if !self.declared.insert(&e.name.name) => "",
            (true, true) => "export var",
            (true, false) => "var",
            (false, _) => "let",
        };
        let text = EnumText {
            decl: e,
            texts,
            head,
        };
        self.put(item.span.lo, item.span.hi, What::Enum(text));
        // `Both = Read | Write` names its members.
        struct Names<'c, 'a>(&'c str, &'c Enums<'a>, Vec<&'a ast::Ident>);
        impl<'a> Visit<'a> for Names<'_, 'a> {
            fn expr(&mut self, x: &'a ast::Expr) {
                if let E::Ident(i) = &x.kind {
                    if self.1.has(self.0, &i.name) {
                        self.2.push(i);
                    }
                }
            }
        }
        let mut names = Names(&e.name.name, &self.enums, vec![]);
        for d in e.variants.iter().filter_map(|v| v.discriminant.as_ref()) {
            walk_expr(d, &mut names);
        }
        for i in names.2 {
            let of = format!("{}.", e.name.name);
            self.put(i.span.lo, i.span.lo, What::Text(of, i.span.lo));
        }
    }

    /// `declare const X: T` is not in the tree: it stands between two items.
    fn ambient(&mut self, module: &ast::Module) {
        let mut at = 0;
        let ends = [Span::new(module.span.file, self.src.len() as u32, 0)];
        // The statements of a module are one item, whose place is from the first to the last of them: one
        // may stand between two.
        let mut spans: Vec<Span> = vec![];
        for item in &module.items {
            match &item.kind {
                ItemKind::Function(f) if is_statements(&f.sig, &f.body) => {
                    spans.extend(f.body.stmts.iter().map(|s| s.span));
                }
                _ => spans.push(item.span),
            }
        }
        spans.retain(|s| s.lo < s.hi);
        // In order of the text: the parser puts the statements of a module last.
        spans.sort_by_key(|s| s.lo);
        for s in spans.iter().chain(&ends) {
            while let Some((lo, word)) = scan::word(self.src, at).filter(|w| w.0 < s.lo) {
                at = lo + word.len() as u32;
                let declares = word == "declare"
                    || word == "export"
                        && scan::word(self.src, at).is_some_and(|w| w.1 == "declare");
                if declares {
                    let end = scan::find(self.src, at, &[';']).filter(|end| *end < s.lo);
                    let end = end.unwrap_or_else(|| self.last_before(at, s.lo));
                    self.cut_whole(Span::new(s.file, lo, end));
                    at = end;
                }
                at = scan::next(self.src, at, ";").unwrap_or(at);
            }
            at = at.max(s.hi);
        }
    }

    /// The end of the last sign from `at` to `end`, comments apart.
    fn last_before(&self, mut at: u32, end: u32) -> u32 {
        loop {
            let next = scan::skip(self.src, at);
            match self.src[next as usize..].chars().next() {
                Some(c) if next < end => at = next + c.len_utf8() as u32,
                _ => return at,
            }
        }
    }

    /// The type arguments of tags, which count as a type's place for what they name.
    fn tag_types(&mut self, j: &'a ast::JsxElement) {
        if let (Some(n), false) = (&j.name, j.type_args.is_empty()) {
            self.angle(n.span().hi);
        }
        for a in &j.attrs {
            if let ast::JsxAttr::Named {
                value: Some(ast::JsxAttrValue::Element(inner)),
                ..
            } = a
            {
                self.tag_types(inner);
            }
        }
        for c in &j.children {
            if let ast::JsxChild::Element(inner) = c {
                self.tag_types(inner);
            }
        }
    }
}

fn literal(lit: &ast::Lit) -> Option<String> {
    Some(match lit {
        ast::Lit::Str(s) => string(s),
        ast::Lit::Int { value, .. } => value.get().to_string(),
        ast::Lit::Float { value, .. } if value.is_finite() => value.to_string(),
        ast::Lit::Float { .. } => return None,
        ast::Lit::Bool(b) => b.to_string(),
        ast::Lit::Null => "null".to_string(),
        ast::Lit::Undefined => "undefined".to_string(),
    })
}

/// The parser makes the statements of a module a function of theirs, which nothing names.
pub(crate) fn is_statements(sig: &ast::FnSig, body: &ast::Block) -> bool {
    sig.span == body.span
}

/// The end of a written result, `: T` and Velt's `throws E`.
fn result_end(ret: Option<&ast::TypeExpr>, throws: Option<&ast::TypeExpr>) -> Option<u32> {
    ret.into_iter().chain(throws).map(|t| t.span.hi).max()
}

impl<'a> Visit<'a> for Cuts<'a> {
    fn item(&mut self, item: &'a ast::Item) {
        match &item.kind {
            ItemKind::TypeAlias(_)
            | ItemKind::Interface(_)
            | ItemKind::Augment(_)
            | ItemKind::Namespace(_)
            | ItemKind::ExternFn(_) => self.cut_whole(item.span),
            ItemKind::Class(t) if t.c_type => self.cut_whole(item.span),
            ItemKind::Class(t) => self.type_decl(item.span, t),
            ItemKind::Function(f) => {
                // `export default` is before each, and part of the place of the first alone.
                let mut at = item.span.lo;
                for o in &f.overloads {
                    let lo = scan::skip(self.src, scan::next_all(self.src, at, ";"));
                    self.cut_whole(Span::new(o.span.file, lo.min(o.span.lo), o.span.hi));
                    at = o.span.hi;
                }
            }
            ItemKind::Enum(e) => self.enumeration(item, e),
            ItemKind::Struct(t) => self.error("a `struct`", t.name.span),
            ItemKind::Extend(x) => self.error("an `extend` block", x.target.span),
            ItemKind::Var(_) | ItemKind::Import(_) => {}
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, body: &'a ast::Block) {
        if !is_statements(sig, body) {
            self.sig(sig);
        }
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        match &s.kind {
            ast::StmtKind::ForOf { pattern, .. } => walk_pattern(pattern, self),
            ast::StmtKind::Try {
                catch: Some((Some(p), _)),
                ..
            } => {
                walk_pattern(p, self);
                // `catch (e: unknown)`: the tree has no place for the type.
                let end = scan::find(self.src, p.span.hi, &[')']);
                self.annotation(p.span.hi, end);
            }
            ast::StmtKind::Unsafe(_) => self.error("`unsafe`", s.span),
            _ => {}
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        // The parser declares it for a module that has `import.meta`, whose place this is.
        if matches!(&v.pattern.kind, ast::PatternKind::Ident(i) if i.name == ast::IMPORT_META) {
            return;
        }
        walk_pattern(&v.pattern, self);
        self.annotation(v.pattern.span.hi, v.ty.as_ref().map(|t| t.span.hi));
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Lit(
                ast::Lit::Int {
                    suffix: Some(s), ..
                }
                | ast::Lit::Float {
                    suffix: Some(s), ..
                },
            ) if s != "n" => self.error("a number's type suffix", e.span),
            E::Object(props) => {
                for p in props {
                    // `{ __DEV__ }` of a name with a value.
                    if let ast::ObjectProp::KeyValue(k, v) = p {
                        if let (true, E::Lit(lit)) = (k.span == v.span, &v.kind) {
                            let value = literal(lit).unwrap_or_default();
                            let text = format!("{}: {value}", k.name);
                            self.put(k.span.lo, k.span.hi, What::Text(text, k.span.lo));
                        }
                    }
                }
            }
            // A name that `define` in package.velt gives a value.
            E::Lit(lit) if self.is_defined(e.span) => {
                if let Some(mut value) = literal(lit) {
                    // `5.toFixed()` is no JavaScript.
                    if scan::next(self.src, e.span.hi, ".").is_some() {
                        value = format!("({value})");
                    }
                    self.put(e.span.lo, e.span.hi, What::Text(value, e.span.lo));
                }
            }
            E::StructLit { .. } => self.error("a struct literal", e.span),
            E::Unsafe(_) => self.error("`unsafe`", e.span),
            E::Index { more, .. } if !more.is_empty() => {
                self.error("an index of several values", e.span);
            }
            E::NonNull(x) => self.cut(x.span.hi, e.span.hi),
            // `import("./page")`, as `ParseOptions::for_js` reads it.
            E::Call { callee, args, .. } if matches!(&callee.kind, E::Ident(i) if i.name == "import") => {
                if let Some(E::Lit(ast::Lit::Str(from))) = args.first().map(|a| &a.kind) {
                    let at = args[0].span;
                    self.imports.push(Imported {
                        from: from.clone(),
                        span: at,
                        names: vec![],
                    });
                    self.put(at.lo, at.hi, What::Specifier(from));
                }
            }
            E::Cast { expr, .. } => self.cut_after_value(expr.span.hi, e.span.hi),
            E::Call {
                callee,
                type_args,
                args,
                ..
            } if !type_args.is_empty() => match &args[..] {
                // `x satisfies T`.
                [x] if x.span.lo == callee.span.lo => self.cut_after_value(x.span.hi, e.span.hi),
                _ => self.angle(callee.span.hi),
            },
            // `` tag<T>`…` ``, which the parser reads as two comparisons.
            E::Binary {
                op: ast::BinaryOp::Gt,
                lhs,
                rhs,
            } if matches!(&rhs.kind, E::Template { .. } | E::Lit(ast::Lit::Str(_)))
                && self.src[rhs.span.lo as usize..].starts_with('`')
                && matches!(
                    &lhs.kind,
                    E::Binary {
                        op: ast::BinaryOp::Lt,
                        ..
                    }
                ) =>
            {
                let message = "tagged template literals are not supported yet";
                self.errors.push(Diagnostic::error(message, e.span));
            }
            E::New { class, .. } => self.class(class),
            E::Arrow { .. } => self.arrow(e),
            E::Jsx(j) => {
                self.put(e.span.lo, e.span.hi, What::Tsx(j));
                self.tag_types(j);
            }
            _ => {}
        }
    }
}
