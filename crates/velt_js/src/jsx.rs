//! Writing the text: what stays is copied, what goes leaves white space, and TSX is written as
//! the calls or shapes its runtime takes.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast::{
    self, ExprKind as E, JsxAttr, JsxAttrName, JsxAttrValue, JsxChild, JsxElement,
};

use crate::cuts::{Cuts, EnumText, What};
use crate::map::{string, Out};
use crate::{How, Tsx};

pub(crate) struct Writer<'c, 'a> {
    src: &'a str,
    cuts: &'c Cuts<'a>,
    how: &'c How<'c>,
    /// What the names TSX adds start with: nothing in the module has it.
    own: String,
    /// The shapes, declared at the top.
    shapes: Vec<Out>,
    /// Which of a runtime's functions ([`NAMES`]) are called.
    called: [bool; NAMES.len()],
    errors: Vec<Diagnostic>,
}

/// What a value of a shape is, as its runtime numbers them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Anything,
    Text,
    Attribute,
    Handler,
    Model,
    Style,
    Spread,
}

impl Kind {
    /// The function of the runtime that does what it asks, where only some pages have one.
    fn function(self) -> Option<&'static str> {
        match self {
            Kind::Model => Some("model"),
            Kind::Style => Some("style"),
            Kind::Spread => Some("attributes"),
            _ => None,
        }
    }

    /// Of an attribute whose value is an expression.
    fn of(name: &str) -> Kind {
        let handler = |n: &str| n.starts_with(|c: char| c.is_ascii_uppercase());
        match name {
            "model" => Kind::Model,
            "style" => Kind::Style,
            _ if name.strip_prefix("on").is_some_and(handler) => Kind::Handler,
            _ => Kind::Attribute,
        }
    }
}

/// The values of a shape being written.
#[derive(Default)]
struct Values {
    values: Vec<Out>,
    kinds: Vec<Kind>,
    key: Option<Out>,
}

impl Values {
    fn add(&mut self, v: Out, kind: Kind) -> usize {
        self.values.push(v);
        self.kinds.push(kind);
        self.values.len() - 1
    }
}

/// The functions of a runtime, in the order they are imported.
const NAMES: [&str; 10] = [
    "jsx",
    "jsxs",
    "Fragment",
    "attributes",
    "block",
    "child",
    "model",
    "spread",
    "style",
    "template",
];

impl<'c, 'a> Writer<'c, 'a> {
    pub fn new(src: &'a str, cuts: &'c Cuts<'a>, how: &'c How<'c>) -> Self {
        let mut own = "_".to_string();
        while NAMES
            .iter()
            .chain(&["shape"])
            .any(|n| src.contains(&format!("{own}{n}")))
        {
            own.push('_');
        }
        Writer {
            src,
            cuts,
            how,
            own,
            shapes: vec![],
            called: Default::default(),
            errors: vec![],
        }
    }

    pub fn module(mut self, module: &ast::Module) -> Result<Out, Vec<Diagnostic>> {
        // `#!/usr/bin/env …` stays the first line.
        let first = match self.src.find('\n') {
            Some(n) if self.src.starts_with("#!") => n as u32 + 1,
            _ => 0,
        };
        let mut body = Out::default();
        self.copy(first, self.src.len() as u32, &mut body);
        if !self.errors.is_empty() {
            return Err(self.errors);
        }
        let mut out = Out::default();
        out.copy(self.src, 0, first);
        if self.called.contains(&true) {
            let (Tsx::Calls(from) | Tsx::Shapes(from)) = self.how.tsx;
            let called = NAMES.iter().zip(self.called).filter(|(_, called)| *called);
            let names = called.map(|(n, _)| format!("{n} as {}{n}", self.own));
            let names = names.collect::<Vec<_>>().join(", ");
            let from = string(&(self.how.specifier)(from));
            out.own(
                &format!("import {{ {names} }} from {from}; "),
                module.span.lo,
            );
            for shape in self.shapes {
                out.add(shape);
            }
        }
        out.add(body);
        Ok(out)
    }

    /// The text from `lo` to `hi`, with its edits.
    fn copy(&mut self, lo: u32, hi: u32, out: &mut Out) {
        let cuts = self.cuts;
        let mut at = lo;
        for e in &cuts.edits[cuts.edits.partition_point(|e| e.lo < lo)..] {
            if e.lo >= hi && e.hi > e.lo || e.lo > hi {
                break;
            }
            if e.lo < at || e.hi > hi {
                continue;
            }
            self.take(at, e.lo, out);
            self.edit(e.lo, e.hi, &e.what, out);
            at = e.hi;
        }
        self.take(at, hi, out);
    }

    /// The text from `lo` to `hi` as it stands; of a small one its tokens, with a gap where
    /// something else stood.
    fn take(&mut self, lo: u32, hi: u32, out: &mut Out) {
        let Some(tokens) = self.how.small else {
            return out.copy(self.src, lo, hi);
        };
        let mut at = lo;
        for t in &tokens[tokens.partition_point(|t| t.end <= lo)..] {
            if t.start >= hi {
                break;
            }
            let (from, to) = (t.start.max(lo), t.end.min(hi));
            if at < from {
                out.gap(self.src[at as usize..from as usize].contains('\n'));
            }
            out.token(self.src, from, to);
            at = to;
        }
        if at < hi {
            out.gap(self.src[at as usize..hi as usize].contains('\n'));
        }
    }

    /// White space in the place of the text from `lo` to `hi`; in a small text a gap.
    fn blanked(&mut self, lo: u32, hi: u32, out: &mut Out) {
        match self.how.small {
            Some(_) => out.gap(self.src[lo as usize..hi as usize].contains('\n')),
            None => out.text += &self.blank(lo, hi),
        }
    }

    fn edit(&mut self, lo: u32, hi: u32, what: &What<'a>, out: &mut Out) {
        match what {
            What::Blank => match self.how.small {
                Some(_) => self.blanked(lo, hi, out),
                None => out.own(&self.blank(lo, hi), lo),
            },
            What::First(c) => {
                out.own(&c.to_string(), lo);
                self.blanked(lo + 1, hi, out);
            }
            What::Last(c) => {
                let last = self.src[..hi as usize].chars().next_back();
                let end = hi - last.map_or(0, |c| c.len_utf8() as u32);
                match self.how.small {
                    Some(_) => self.blanked(lo, end, out),
                    None => out.own(&self.blank(lo, end), lo),
                }
                out.own(&c.to_string(), lo);
            }
            What::Text(text, from) => out.own(text, *from),
            What::Specifier(from) => {
                let to = (self.how.specifier)(from);
                if to == *from {
                    out.copy(self.src, lo, hi);
                } else {
                    out.own(&string(&to), lo);
                }
            }
            What::Enum(e) => self.lined(lo, hi, out, |w, out| w.enumeration(e, lo, out)),
            What::Tsx(j) => self.lined(lo, hi, out, |w, out| w.element(j, out)),
        }
    }

    /// White space as wide as the text from `lo` to `hi`, with its line breaks.
    fn blank(&self, lo: u32, hi: u32) -> String {
        let mut out = String::with_capacity((hi - lo) as usize);
        for c in self.src[lo as usize..hi as usize].chars() {
            match c {
                '\n' | '\r' => out.push(c),
                c => out.extend(std::iter::repeat_n(' ', c.len_utf16())),
            }
        }
        out
    }

    /// Something written anew, with as many lines as what it stands for, so that later ones keep
    /// their number.
    fn lined(&mut self, lo: u32, hi: u32, out: &mut Out, write: impl FnOnce(&mut Self, &mut Out)) {
        let from = out.text.len();
        write(self, out);
        let lines = |t: &str| t.matches('\n').count();
        let had = lines(&self.src[lo as usize..hi as usize]);
        let missing = match self.how.small {
            Some(_) => 0,
            None => had.saturating_sub(lines(&out.text[from..])),
        };
        out.text.extend(std::iter::repeat_n('\n', missing));
    }

    /// `var E = {}; E[E["A"] = 0] = "A"; E["B"] = "b";`: a number's name is found by it too.
    fn enumeration(&mut self, e: &EnumText<'a>, at: u32, out: &mut Out) {
        let name = &e.decl.name.name;
        if !e.head.is_empty() {
            out.own(&format!("{} {name} = {{}};", e.head), at);
        }
        let mut next = "0".to_string();
        for (v, text) in e.decl.variants.iter().zip(&e.texts) {
            let key = string(&v.name.name);
            let mut value = Out::default();
            match &v.discriminant {
                Some(d) => {
                    self.copy(d.span.lo, d.span.hi, &mut value);
                }
                None => value.own(&next, v.span.lo),
            }
            let (open, close) = if !text {
                (format!(" {name}[{name}[{key}] = "), format!("] = {key};"))
            } else {
                (format!(" {name}[{key}] = "), ";".to_string())
            };
            out.own(&open, v.span.lo);
            out.add(value);
            out.own(&close, v.span.lo);
            next = format!("{name}[{key}] + 1");
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) -> Out {
        let mut out = Out::default();
        self.copy(e.span.lo, e.span.hi, &mut out);
        out
    }

    /// The name under which the runtime's function `name` is imported.
    fn runtime(&mut self, name: &str) -> String {
        if let Some(i) = NAMES.iter().position(|n| *n == name) {
            self.called[i] = true;
        }
        format!("{}{name}", self.own)
    }

    fn error(&mut self, message: &str, span: Span) {
        self.errors.push(Diagnostic::error(message, span));
    }

    fn element(&mut self, j: &'a JsxElement, out: &mut Out) {
        match self.how.tsx {
            Tsx::Calls(_) => self.call(j, out),
            Tsx::Shapes(_) if is_host(j) || j.name.is_none() => self.block(j, out),
            Tsx::Shapes(_) => self.call(j, out),
        }
    }

    /// `jsx(tag, { props, children }, key)`; `child(…)` for a component among shapes.
    fn call(&mut self, j: &'a JsxElement, out: &mut Out) {
        let at = j.span.lo;
        let mut many = false;
        let mut children: Vec<Out> = vec![];
        for c in &j.children {
            let mut o = Out::default();
            match c {
                JsxChild::Text { value, span } => o.own(&string(value), span.lo),
                JsxChild::Expr { expr: Some(x), .. } => o = self.expr(x),
                JsxChild::Expr { expr: None, .. } => continue,
                JsxChild::Spread { expr, span } => {
                    many = true;
                    o.own("...", span.lo);
                    o.add(self.expr(expr));
                }
                JsxChild::Element(k) => self.element(k, &mut o),
            }
            children.push(o);
        }
        many |= children.len() > 1;
        let function = match self.how.tsx {
            Tsx::Shapes(_) => "child",
            Tsx::Calls(_) if many => "jsxs",
            Tsx::Calls(_) => "jsx",
        };
        out.own(&format!("{}(", self.runtime(function)), at);
        match &j.name {
            None => out.own(&self.runtime("Fragment"), at),
            Some(n) if is_host(j) => out.own(&string(&n.to_source()), n.span().lo),
            Some(n) => out.own(&n.to_source(), n.span().lo),
        }
        out.own(", {", at);
        let mut key = None;
        let mut sep = " ";
        for a in &j.attrs {
            let mut o = Out::default();
            match a {
                JsxAttr::Spread { expr, span } => o = self.spread(expr, *span),
                JsxAttr::Named { name, value, span } => {
                    let v = self.attribute(value.as_ref(), span.lo);
                    if is_key(name) {
                        key = Some(v);
                        continue;
                    }
                    o.own(&format!("{}: ", string(&name.to_source())), span.lo);
                    o.add(v);
                }
            }
            out.own(sep, at);
            out.add(o);
            sep = ", ";
        }
        if !children.is_empty() {
            out.own(sep, at);
            out.own(if many { "children: [" } else { "children: " }, at);
            joined(children, at, out);
            out.own(if many { "] " } else { " " }, at);
        } else if sep != " " {
            out.own(" ", at);
        }
        out.own("}", at);
        if let Some(key) = key {
            out.own(", ", at);
            out.add(key);
        }
        out.own(")", at);
    }

    /// `...x` among properties: of shapes what their runtime makes of `x`.
    fn spread(&mut self, x: &'a ast::Expr, span: Span) -> Out {
        let (open, close) = match self.how.tsx {
            Tsx::Shapes(_) => (format!("...{}(", self.runtime("spread")), ")"),
            Tsx::Calls(_) => ("...".to_string(), ""),
        };
        let mut out = Out::default();
        out.own(&open, span.lo);
        out.add(self.expr(x));
        out.own(close, span.hi);
        out
    }

    fn attribute(&mut self, v: Option<&'a JsxAttrValue>, at: u32) -> Out {
        let mut out = Out::default();
        match v {
            None => out.own("true", at),
            Some(JsxAttrValue::Str { value, span }) => out.own(&string(value), span.lo),
            Some(JsxAttrValue::Expr { expr, .. }) => out = self.expr(expr),
            Some(JsxAttrValue::Element(j)) => self.element(j, &mut out),
        }
        out
    }

    /// An element of the page: its shape goes to the top, its values stay here.
    fn block(&mut self, j: &'a JsxElement, out: &mut Out) {
        let at = j.span.lo;
        let mut values = Values::default();
        let shape = self.shape(j, &mut values);
        let name = format!("{}shape{}", self.own, self.shapes.len());
        let kinds: Vec<String> = values
            .kinds
            .iter()
            .map(|k| (*k as u8).to_string())
            .collect();
        // A page without any such value needs nothing of what does it.
        let mut given: Vec<String> = vec![];
        for kind in [Kind::Model, Kind::Style, Kind::Spread] {
            if let Some(f) = kind.function().filter(|_| values.kinds.contains(&kind)) {
                given.push(format!("{}: {}", kind as u8, self.runtime(f)));
            }
        }
        let given = match given.is_empty() {
            true => String::new(),
            false => format!(", {{ {} }}", given.join(", ")),
        };
        let template = self.runtime("template");
        let mut top = Out::default();
        top.own(
            &format!(
                "const {name} = {template}({shape}, [{}]{given}); ",
                kinds.join(", ")
            ),
            at,
        );
        self.shapes.push(top);
        if values.values.is_empty() && values.key.is_none() {
            return out.own(&format!("{name}.still"), at);
        }
        out.own(&format!("{}({name}, [", self.runtime("block")), at);
        joined(values.values, at, out);
        out.own("]", at);
        if let Some(key) = values.key {
            out.own(", ", at);
            out.add(key);
        }
        out.own(")", at);
    }

    /// `[tag, fixed, live, children]`.
    fn shape(&mut self, j: &'a JsxElement, values: &mut Values) -> String {
        let (mut fixed, mut live) = (vec![], vec![]);
        // Beside a spread what stands later wins, so all of them are one object. It is the first value, so
        // that an input has its `type` before its model is bound.
        let spreads = j.attrs.iter().any(|a| matches!(a, JsxAttr::Spread { .. }));
        let all = spreads.then(|| values.add(Out::default(), Kind::Spread));
        live.extend(all.map(|v| format!("[\"...\", {v}]")));
        let mut object: Vec<Out> = vec![];
        for a in &j.attrs {
            let (name, value, span) = match a {
                JsxAttr::Named { name, value, span } => (name, value.as_ref(), span),
                JsxAttr::Spread { expr, span } => {
                    object.push(self.spread(expr, *span));
                    continue;
                }
            };
            let text = name.to_source();
            let quoted = string(&text);
            let kind = Kind::of(&text);
            match value {
                _ if is_key(name) => values.key = Some(self.attribute(value, span.lo)),
                _ if spreads && kind != Kind::Model => {
                    let mut o = Out::default();
                    o.own(&format!("{quoted}: "), span.lo);
                    o.add(self.attribute(value, span.lo));
                    object.push(o);
                }
                None => fixed.push(format!("{quoted}: \"\"")),
                Some(JsxAttrValue::Str { value, .. }) => {
                    fixed.push(format!("{quoted}: {}", string(value)));
                }
                Some(_) => {
                    let v = self.attribute(value, span.lo);
                    live.push(format!("[{quoted}, {}]", values.add(v, kind)));
                }
            }
        }
        if let Some(v) = all {
            let (at, out) = (j.span.lo, &mut values.values[v]);
            out.own("{ ", at);
            joined(object, at, out);
            out.own(" }", at);
        }
        let mut children = vec![];
        self.shape_children(j, values, &mut children);
        format!(
            "[{}, {{ {} }}, [{}], [{}]]",
            string(&j.name.as_ref().map(|n| n.to_source()).unwrap_or_default()),
            fixed.join(", "),
            live.join(", "),
            children.join(", ")
        )
    }

    fn shape_children(&mut self, j: &'a JsxElement, values: &mut Values, out: &mut Vec<String>) {
        for c in &j.children {
            match c {
                JsxChild::Text { value, .. } => out.push(string(value)),
                JsxChild::Expr { expr: Some(x), .. } => match &x.kind {
                    E::Lit(ast::Lit::Str(s)) => out.push(string(s)),
                    k => {
                        let kind = match k {
                            E::Template { .. } => Kind::Text,
                            _ => Kind::Anything,
                        };
                        let v = self.expr(x);
                        out.push(values.add(v, kind).to_string());
                    }
                },
                JsxChild::Expr { expr: None, .. } => {}
                JsxChild::Spread { span, .. } => {
                    self.error(
                        "an element written as a shape cannot take a spread child",
                        *span,
                    );
                }
                JsxChild::Element(k) if k.name.is_none() => self.shape_children(k, values, out),
                JsxChild::Element(k) if is_host(k) && !has_key(k) => {
                    let shape = self.shape(k, values);
                    out.push(shape);
                }
                JsxChild::Element(k) => {
                    let mut v = Out::default();
                    self.element(k, &mut v);
                    out.push(values.add(v, Kind::Anything).to_string());
                }
            }
        }
    }
}

/// `div`, `my-element`, `svg:rect`: a name of the page's, not of the module's.
fn is_host(j: &JsxElement) -> bool {
    j.name.is_some() && j.tag_root().is_none()
}

fn is_key(name: &JsxAttrName) -> bool {
    matches!(name, JsxAttrName::Ident(i) if i.name == "key")
}

fn has_key(j: &JsxElement) -> bool {
    j.attrs
        .iter()
        .any(|a| matches!(a, JsxAttr::Named { name, .. } if is_key(name)))
}

fn joined(parts: Vec<Out>, at: u32, out: &mut Out) {
    for (i, p) in parts.into_iter().enumerate() {
        if i > 0 {
            out.own(", ", at);
        }
        out.add(p);
    }
}
