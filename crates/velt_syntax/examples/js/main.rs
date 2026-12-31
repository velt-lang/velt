//! A trial (not for a build): a TypeScript or TSX file as JavaScript, from Velt's own syntax tree.
//! Types are cut out of the text and replaced by spaces, so every line and column of what stays is
//! where it was; only TSX, enums and parameter properties are written anew.
//! usage: js [--dev <path>] [--blocks | --automatic <module>] <file>… ; writes to standard output.

mod tsx;

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;

use tsx::{Tsx, Writer};

use velt_common::{SourceMap, Span};
use velt_syntax::ast::{self, ExprKind as E, ItemKind, JsxChild, JsxElement};
use velt_syntax::visit::{walk_module, Visit};

#[derive(Default)]
struct Cuts<'a> {
    src: &'a str,
    /// What goes, and what comes in its place, by where it starts. An outer one hides those in it.
    edits: BTreeMap<u32, (u32, String)>,
    /// The names used as values.
    used: HashSet<String>,
    jsx: Vec<&'a JsxElement>,
    /// In development: the module's path, by which a call learns the name its result is given.
    dev: Option<String>,
    unknown: Vec<String>,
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

impl<'a> Cuts<'a> {
    fn cut(&mut self, lo: u32, hi: u32) {
        self.put(lo, hi, String::new());
    }

    fn put(&mut self, lo: u32, hi: u32, text: String) {
        let e = self.edits.entry(lo).or_insert((hi, text.clone()));
        if hi > e.0 {
            *e = (hi, text);
        }
    }

    /// Where the text before `at`, without white space, ends.
    fn before(&self, at: u32) -> u32 {
        self.src[..at as usize].trim_end().len() as u32
    }

    fn after(&self, at: u32) -> u32 {
        let rest = &self.src[at as usize..];
        at + (rest.len() - rest.trim_start().len()) as u32
    }

    /// A type: with the `:`, `as` or `satisfies` it stands behind; a class's name keeps its place
    /// without its arguments.
    fn a_type(&mut self, t: Span) {
        if t.lo >= t.hi {
            return;
        }
        let end = self.before(t.lo);
        let text = &self.src[..end as usize];
        if text.ends_with(':') {
            let mut lo = self.before(end - 1);
            if self.src[..lo as usize].ends_with(['?', '!']) {
                lo -= 1;
            } else {
                lo = end - 1;
            }
            self.cut(lo, t.hi);
        } else {
            for word in ["as", "satisfies", "implements"] {
                if text.ends_with(word) {
                    self.cut(end - word.len() as u32, t.hi);
                }
            }
        }
    }

    /// `<…>` from the first `<` at or after `at`, if that is what comes next.
    fn angle(&mut self, at: u32) {
        let from = self.after(at);
        let mut depth = 0;
        let bytes = self.src.as_bytes();
        let mut i = from as usize;
        while i < bytes.len() {
            match bytes[i] {
                b'<' => depth += 1,
                b'>' if bytes[i - 1] != b'=' => {
                    depth -= 1;
                    if depth == 0 {
                        return self.cut(from, i as u32 + 1);
                    }
                }
                _ if depth == 0 => return,
                _ => {}
            }
            i += 1;
        }
    }

    /// The class a type in value position names: `new Map<K, V>()`, `extends Base<T>`.
    fn class(&mut self, t: &ast::TypeExpr) {
        if let ast::TypeExprKind::Named { path, args } = &t.kind {
            self.used.insert(path[0].name.clone());
            if !args.is_empty() {
                self.angle(path[path.len() - 1].span.hi);
            }
        }
    }

    /// Words before the name of a member or a parameter.
    fn modifiers(&mut self, from: u32, name: u32) -> bool {
        let mut found = false;
        let mut at = from as usize;
        for word in self.src[from as usize..name as usize].split_inclusive(char::is_whitespace) {
            if MODIFIERS.contains(&word.trim()) {
                self.cut(at as u32, (at + word.trim_end().len()) as u32);
                found = true;
            }
            at += word.len();
        }
        found
    }

    fn sig(&mut self, s: &'a ast::FnSig, body: Option<&ast::Body>) {
        if !s.generics.is_empty() {
            self.angle(s.name.span.hi);
        }
        // `(this: T, x)`.
        if let Some(t) = &s.this_param {
            let word = self.src[..t.span.lo as usize]
                .rfind("this")
                .map_or(t.span.lo, |i| i as u32);
            let next = self.after(t.span.hi);
            self.cut(
                word,
                if self.src[next as usize..].starts_with(',') {
                    next + 1
                } else {
                    t.span.hi
                },
            );
        }
        let mut own = String::new();
        for p in &s.params {
            // `constructor(private readonly id: number)`.
            let start = p.pattern.as_ref().map_or(p.name.span.lo, |x| x.span.lo);
            let line = self.src[..start as usize]
                .rfind(['(', ','])
                .map_or(0, |i| i as u32 + 1);
            if s.name.name == "constructor" && self.modifiers(line, start) {
                let _ = write!(own, " this.{0} = {0};", p.name.name);
            }
            // `name?`, without a type.
            let end = p.pattern.as_ref().map_or(p.name.span.hi, |x| x.span.hi);
            if p.optional && self.src[end as usize..].starts_with('?') {
                self.cut(end, end + 1);
            }
        }
        if let (false, Some(b)) = (own.is_empty(), body) {
            let sup = b.stmts.iter().find(|x| matches!(&x.kind, ast::StmtKind::Expr(e) if matches!(&e.kind, E::Call { callee, .. } if matches!(callee.kind, E::Super))));
            let at = sup.map_or(b.span.lo + 1, |x| x.span.hi);
            self.put(at, at, own);
        }
    }

    fn type_decl(&mut self, item: Span, t: &'a ast::TypeDecl) {
        self.modifiers(item.lo, t.name.span.lo);
        if !t.generics.is_empty() {
            self.angle(t.name.span.hi);
        }
        if let Some(x) = &t.extends {
            self.class(x);
        }
        if let (Some(first), Some(last)) = (t.implements.first(), t.implements.last()) {
            let end = self.before(first.span.lo);
            self.cut(end - "implements".len() as u32, last.span.hi);
        }
        for f in &t.fields {
            if self.edits.contains_key(&f.span.lo) || f.name.span.lo >= f.name.span.hi {
                continue;
            }
            if f.declared_only {
                self.cut(f.span.lo, f.span.hi);
                continue;
            }
            let line = self.src[..f.name.span.lo as usize]
                .rfind(['\n', ';', '{', '}'])
                .map_or(0, |i| i as u32 + 1);
            self.modifiers(line, f.name.span.lo);
        }
        for m in &t.methods {
            let (sig, name) = (&m.decl.sig, m.decl.sig.name.span.lo);
            if m.is_abstract {
                self.cut(sig.span.lo, sig.span.hi);
            }
            let line = self.src[..name as usize]
                .rfind(['\n', ';', '{', '}'])
                .map_or(0, |i| i as u32 + 1);
            self.modifiers(line, name);
        }
        if let Some(c) = &t.constructor {
            self.sig(&c.sig, Some(&c.body));
        }
    }

    /// The text from `lo` to `hi` with its edits.
    fn text(&self, lo: u32, hi: u32) -> String {
        let (mut out, mut at) = (String::new(), lo);
        for (&from, (to, with)) in self.edits.range(lo..hi.max(lo + 1)) {
            if from < at || *to > hi {
                continue;
            }
            out += &self.src[at as usize..from as usize];
            if with.is_empty() {
                // Lines and columns stay.
                out.extend(self.src[from as usize..*to as usize].chars().map(|c| {
                    if c == '\n' {
                        '\n'
                    } else {
                        ' '
                    }
                }));
            } else {
                out += with;
            }
            at = *to;
        }
        out + &self.src[at as usize..hi as usize]
    }
}

impl<'a> Visit<'a> for Cuts<'a> {
    fn item(&mut self, item: &'a ast::Item) {
        let whole = item.span;
        match &item.kind {
            ItemKind::TypeAlias(_)
            | ItemKind::Interface(_)
            | ItemKind::Augment(_)
            | ItemKind::ExternFn(_) => {
                self.cut(whole.lo, whole.hi);
            }
            ItemKind::Import(i) if i.type_only => self.cut(whole.lo, whole.hi),
            // `export type { A } from "./a"`.
            ItemKind::Import(i) if !i.names.is_empty() && i.names.iter().all(|n| n.type_only) => {
                self.cut(whole.lo, whole.hi);
            }
            ItemKind::Class(t) => self.type_decl(whole, t),
            ItemKind::Function(f) => {
                for o in &f.overloads {
                    self.cut(o.span.lo, o.span.hi);
                }
            }
            ItemKind::Enum(e) => {
                let mut out = format!(
                    "{}var {} = {{}};",
                    if item.exported { "export " } else { "" },
                    e.name.name
                );
                let mut next = "0".to_string();
                for v in &e.variants {
                    let (n, k) = (&e.name.name, &v.name.name);
                    match &v.discriminant {
                        Some(d) if matches!(d.kind, E::Lit(ast::Lit::Str(_))) => {
                            let _ = write!(
                                out,
                                " {n}[{k:?}] = {};",
                                &self.src[d.span.lo as usize..d.span.hi as usize]
                            );
                        }
                        d => {
                            if let Some(d) = d {
                                next = self.src[d.span.lo as usize..d.span.hi as usize].to_string();
                            }
                            let _ = write!(out, " {n}[{n}[{k:?}] = {next}] = {k:?};");
                            next = format!("{n}[{k:?}] + 1");
                        }
                    }
                }
                self.put(whole.lo, whole.hi, out);
            }
            ItemKind::Struct(_) | ItemKind::Extend(_) | ItemKind::Namespace(_) => {
                self.unknown
                    .push("a declaration JavaScript hasn't".to_string());
            }
            _ => {}
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, body: &'a ast::Block) {
        let _ = body;
        if sig.name.name != "constructor" {
            self.sig(sig, None);
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            E::Ident(i) => {
                self.used.insert(i.name.clone());
            }
            E::Object(ps) => {
                for p in ps {
                    match p {
                        ast::ObjectProp::Shorthand(i) => {
                            self.used.insert(i.name.clone());
                        }
                        ast::ObjectProp::Method(f) => self.sig(&f.sig, None),
                        _ => {}
                    }
                }
            }
            E::Function(f) => self.sig(&f.sig, None),
            E::NonNull(x) => self.cut(x.span.hi, e.span.hi),
            E::Call {
                callee, type_args, ..
            } if !type_args.is_empty() => self.angle(callee.span.hi),
            E::New { class, .. } | E::InstanceOf { ty: class, .. } => self.class(class),
            E::Arrow {
                type_params,
                params,
                ..
            } => {
                if !type_params.is_empty() {
                    // Before the list of a method (`run<T>(f) { … }`) stands its name.
                    let word = &self.src[e.span.lo as usize..];
                    let name = word
                        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                        .unwrap_or(0);
                    self.angle(e.span.lo + name as u32);
                }
                for p in params.iter() {
                    let end = p.pattern.as_ref().map_or(p.name.span.hi, |x| x.span.hi);
                    if p.optional && self.src[end as usize..].starts_with('?') {
                        self.cut(end, end + 1);
                    }
                }
            }
            E::Jsx(j) => {
                self.jsx.push(j);
                if let Some(root) = j.tag_root() {
                    self.used.insert(root.name.clone());
                }
                for c in &j.children {
                    self.inner(c);
                }
            }
            E::StructLit { .. } | E::Unsafe(_) => self
                .unknown
                .push("an expression JavaScript hasn't".to_string()),
            _ => {}
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        let (Some(path), ast::PatternKind::Ident(name), Some(init)) =
            (&self.dev, &v.pattern.kind, &v.init)
        else {
            return;
        };
        if matches!(init.kind, E::Call { .. }) {
            let named = format!("(_n({:?}), ", format!("{path}#{}", name.name));
            self.put(init.span.lo, init.span.lo, named);
            self.put(init.span.hi, init.span.hi, ")".to_string());
        }
    }

    fn ty(&mut self, t: &'a ast::TypeExpr) {
        self.a_type(t.span);
    }
}

impl<'a> Cuts<'a> {
    fn inner(&mut self, c: &'a JsxChild) {
        if let JsxChild::Element(j) = c {
            if let Some(root) = j.tag_root() {
                self.used.insert(root.name.clone());
            }
            j.children.iter().for_each(|c| self.inner(c));
        }
    }
}

fn written(src: &str, how: Tsx, from: &str, dev: Option<String>) -> Result<String, String> {
    let mut sm = SourceMap::new();
    let id = sm.add("file.tsx".to_string(), src.to_string());
    let (module, diags) = velt_syntax::parse_file(id, src);
    if !diags.is_empty() {
        return Err(diags.iter().map(|d| d.render(&sm)).collect());
    }
    let mut cuts = Cuts {
        src,
        dev,
        ..Cuts::default()
    };
    walk_module(&module, &mut cuts);
    if !cuts.unknown.is_empty() {
        return Err(cuts.unknown.join("; "));
    }
    // What is named in the text that is left, comments apart, is used as a value: the walk doesn't
    // see every place (a computed key, a default in a pattern).
    let rest = module
        .items
        .iter()
        .filter(|i| !matches!(i.kind, ItemKind::Import(_)));
    let rest: String = rest
        .map(|i| cuts.text(i.span.lo, i.span.hi) + "\n")
        .collect();
    let mut words = String::new();
    let mut chars = rest.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let skip = match (c, chars.peek().map(|x| x.1)) {
            ('/', Some('/')) => rest[at..].find('\n'),
            ('/', Some('*')) => rest[at..].find("*/").map(|n| n + 2),
            _ => None,
        };
        match skip {
            Some(n) => while chars.next_if(|(i, _)| *i < at + n).is_some() {},
            None => words.push(c),
        }
    }
    let names = words.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'));
    cuts.used.extend(names.map(String::from));
    // `export { a };` of the module's own.
    for item in &module.items {
        if let ItemKind::Import(i) = &item.kind {
            if item.exported && i.from.is_empty() {
                cuts.used
                    .extend(i.names.iter().map(|n| n.name.name.clone()));
            }
        }
    }
    // An import that is only used as a type is none.
    for item in &module.items {
        let ItemKind::Import(i) = &item.kind else {
            continue;
        };
        if i.type_only
            || i.namespace.is_some()
            || i.names.is_empty()
            || item.span.lo >= item.span.hi
        {
            continue;
        }
        let kept = |n: &ast::ImportName| {
            !n.type_only
                && (item.exported
                    || cuts
                        .used
                        .contains(&n.alias.as_ref().unwrap_or(&n.name).name))
        };
        let dropped: Vec<&ast::ImportName> = i.names.iter().filter(|n| !kept(n)).collect();
        if dropped.len() == i.names.len() {
            cuts.cut(item.span.lo, item.span.hi);
            continue;
        }
        for n in dropped {
            let mut lo = n.name.span.lo;
            let end = cuts.before(lo);
            if n.type_only && src[..end as usize].ends_with("type") {
                lo = end - 4;
            }
            let hi = n.alias.as_ref().unwrap_or(&n.name).span.hi;
            let next = cuts.after(hi);
            cuts.cut(
                lo,
                if src[next as usize..].starts_with(',') {
                    next + 1
                } else {
                    hi
                },
            );
        }
    }
    let mut outer: Vec<(Span, &JsxElement)> = vec![];
    for j in &cuts.jsx {
        if !cuts
            .jsx
            .iter()
            .any(|o| o.span != j.span && o.span.lo <= j.span.lo && j.span.hi <= o.span.hi)
        {
            outer.push((j.span, j));
        }
    }
    let blocks = matches!(how, Tsx::Blocks);
    let some = !outer.is_empty();
    let mut w = Writer {
        cuts: &cuts,
        how,
        templates: vec![],
    };
    let body = w.with(Span::new(module.span.file, 0, src.len() as u32), outer);
    let head = match (some, blocks) {
        (false, _) => String::new(),
        (_, true) => format!(
            "import {{ block as _b, child as _c, template as _tpl }} from {:?}; {} ",
            format!("{from}/block"),
            w.templates.join(" ")
        ),
        (_, false) => format!(
            "import {{ jsx as _jsx, jsxs as _jsxs, Fragment as _Fragment }} from {:?}; ",
            format!("{from}/jsx-runtime")
        ),
    };
    let names = if cuts.dev.is_some() {
        format!("import {{ _n }} from {from:?}; ")
    } else {
        String::new()
    };
    Ok(names + &head + &body)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut how = "--blocks".to_string();
    let mut from = "ui".to_string();
    let mut files = vec![];
    let mut dev = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--blocks" => how = a,
            "--dev" => dev = args.next(),
            "--automatic" => {
                how = a;
                from = args.next().expect("a module");
            }
            _ => files.push(a),
        }
    }
    let mut spent = std::time::Duration::ZERO;
    for f in &files {
        let src = std::fs::read_to_string(f).expect("a file");
        let start = std::time::Instant::now();
        let out = written(
            &src,
            if how == "--blocks" {
                Tsx::Blocks
            } else {
                Tsx::Automatic
            },
            &from,
            dev.clone(),
        );
        spent += start.elapsed();
        match out {
            Ok(text) => print!("{text}"),
            Err(e) => {
                eprintln!("{f}: {e}");
                std::process::exit(1);
            }
        }
    }
    if std::env::var_os("JS_TIME").is_some() {
        eprintln!(
            "{} files in {:.2} ms",
            files.len(),
            spent.as_secs_f64() * 1000.0
        );
    }
}
