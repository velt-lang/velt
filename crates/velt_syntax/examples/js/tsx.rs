//! TSX as JavaScript, in the two forms runtimes take.

use velt_common::Span;
use velt_syntax::ast::{
    self, ExprKind as E, JsxAttr, JsxAttrName, JsxAttrValue, JsxChild, JsxElement,
};
use velt_syntax::visit::Visit;

use super::Cuts;

/// How TSX is written.
pub enum Tsx {
    /// One template for each place, and the values of its holes (the study's browser runtime).
    Blocks,
    /// `jsx(tag, props, key)`, as `tsc` does with `react-jsx`.
    Automatic,
}

pub struct Writer<'c, 'a> {
    pub cuts: &'c Cuts<'a>,
    pub how: Tsx,
    pub templates: Vec<String>,
}

const KINDS: [&str; 5] = ["0", "1", "2", "3", "4"];

impl<'a> Writer<'_, 'a> {
    /// TSX inside an expression is written first, into the text around it.
    fn source(&mut self, e: &'a ast::Expr) -> String {
        struct Inside<'a>(Vec<(Span, &'a JsxElement)>);
        impl<'a> Visit<'a> for Inside<'a> {
            fn expr(&mut self, e: &'a ast::Expr) {
                if let E::Jsx(j) = &e.kind {
                    if !self
                        .0
                        .iter()
                        .any(|(s, _)| s.lo <= e.span.lo && e.span.hi <= s.hi)
                    {
                        self.0.push((j.span, j));
                    }
                }
            }
        }
        let mut inside = Inside(vec![]);
        velt_syntax::visit::walk_expr(e, &mut inside);
        self.with(e.span, inside.0)
    }

    pub fn with(&mut self, s: Span, mut jsx: Vec<(Span, &'a JsxElement)>) -> String {
        jsx.sort_by_key(|(s, _)| s.lo);
        let (mut out, mut at) = (String::new(), s.lo);
        for (span, j) in jsx {
            out += &self.cuts.text(at, span.lo);
            let text = self.element(j);
            out += &text;
            // Later lines keep their numbers.
            let lines = |t: &str| t.matches('\n').count();
            let had = lines(&self.cuts.src[span.lo as usize..span.hi as usize]);
            out += &"\n".repeat(had.saturating_sub(lines(&text)));
            at = span.hi;
        }
        out + &self.cuts.text(at, s.hi)
    }

    fn name(j: &JsxElement) -> Option<String> {
        j.name.as_ref().map(|n| n.to_source())
    }

    fn is_host(j: &JsxElement) -> bool {
        Self::name(j)
            .is_some_and(|n| n.starts_with(|c: char| c.is_ascii_lowercase()) && !n.contains('.'))
    }

    fn attr(&mut self, v: &'a Option<JsxAttrValue>) -> String {
        match v {
            None => "true".to_string(),
            Some(JsxAttrValue::Str { value, .. }) => format!("{value:?}"),
            Some(JsxAttrValue::Expr { expr, .. }) => self.source(expr),
            Some(JsxAttrValue::Element(j)) => self.element(j),
        }
    }

    fn attr_name(n: &JsxAttrName) -> String {
        match n {
            JsxAttrName::Ident(i) => i.name.clone(),
            JsxAttrName::Namespaced(a, b) => format!("{}:{}", a.name, b.name),
        }
    }

    fn props(&mut self, j: &'a JsxElement, extra: Option<String>) -> (String, Option<String>) {
        let (mut out, mut key) = (vec![], None);
        for a in &j.attrs {
            match a {
                JsxAttr::Spread { expr, .. } => out.push(format!("...{}", self.source(expr))),
                JsxAttr::Named { name, value, .. } if Self::attr_name(name) == "key" => {
                    key = Some(self.attr(value))
                }
                JsxAttr::Named { name, value, .. } => {
                    out.push(format!("{:?}: {}", Self::attr_name(name), self.attr(value)));
                }
            }
        }
        out.extend(extra);
        (format!("{{ {} }}", out.join(", ")), key)
    }

    fn children(&mut self, j: &'a JsxElement) -> Vec<String> {
        let mut out = vec![];
        for c in &j.children {
            match c {
                JsxChild::Text { value, .. } => out.push(format!("{value:?}")),
                JsxChild::Expr { expr: Some(x), .. } => out.push(self.source(x)),
                JsxChild::Expr { .. } => {}
                JsxChild::Spread { expr, .. } => out.push(format!("...{}", self.source(expr))),
                JsxChild::Element(j) => out.push(self.element(j)),
            }
        }
        out
    }

    fn element(&mut self, j: &'a JsxElement) -> String {
        if matches!(self.how, Tsx::Automatic) || (j.name.is_some() && !Self::is_host(j)) {
            let kids = self.children(j);
            let many = kids.len() > 1;
            let kids = (!kids.is_empty()).then(|| {
                format!(
                    "children: {}",
                    if many {
                        format!("[{}]", kids.join(", "))
                    } else {
                        kids[0].clone()
                    }
                )
            });
            let (props, key) = self.props(j, kids);
            let tag = match Self::name(j) {
                None => "_Fragment".to_string(),
                Some(n) if Self::is_host(j) => format!("{n:?}"),
                Some(n) => n,
            };
            let f = match (&self.how, many) {
                (Tsx::Blocks, _) => "_c",
                (_, true) => "_jsxs",
                (_, false) => "_jsx",
            };
            return format!(
                "{f}({tag}, {props}{})",
                key.map(|k| format!(", {k}")).unwrap_or_default()
            );
        }
        let (mut holes, mut kinds, mut key) = (vec![], vec![], None);
        let spec = self.host(j, &mut holes, &mut kinds, &mut key);
        let t = format!("_t{}", self.templates.len());
        self.templates
            .push(format!("const {t} = _tpl({spec}, [{}]);", kinds.join(", ")));
        match (holes.is_empty(), key) {
            (true, None) => format!("{t}.still"),
            (_, key) => format!(
                "_b({t}, [{}]{})",
                holes.join(", "),
                key.map(|k| format!(", {k}")).unwrap_or_default()
            ),
        }
    }

    fn host(
        &mut self,
        j: &'a JsxElement,
        holes: &mut Vec<String>,
        kinds: &mut Vec<&'static str>,
        key: &mut Option<String>,
    ) -> String {
        let (mut fixed, mut live) = (vec![], vec![]);
        for a in &j.attrs {
            let JsxAttr::Named { name, value, .. } = a else {
                panic!("a spread on an element: not in this trial");
            };
            let n = Self::attr_name(name);
            match value {
                _ if n == "key" => *key = Some(self.attr(value)),
                None => fixed.push(format!("{n:?}: \"\"")),
                Some(JsxAttrValue::Str { value, .. }) => fixed.push(format!("{n:?}: {value:?}")),
                Some(_) => {
                    live.push(format!("[{n:?}, {}]", holes.len()));
                    let on =
                        n.starts_with("on") && n[2..].starts_with(|c: char| c.is_ascii_uppercase());
                    kinds.push(if n == "model" {
                        KINDS[4]
                    } else if on {
                        KINDS[3]
                    } else {
                        KINDS[2]
                    });
                    let v = self.attr(value);
                    holes.push(v);
                }
            }
        }
        let kids = self.template_children(j, holes, kinds);
        format!(
            "[{:?}, {{ {} }}, [{}], [{}]]",
            Self::name(j).unwrap_or_default(),
            fixed.join(", "),
            live.join(", "),
            kids.join(", ")
        )
    }

    fn template_children(
        &mut self,
        j: &'a JsxElement,
        holes: &mut Vec<String>,
        kinds: &mut Vec<&'static str>,
    ) -> Vec<String> {
        let mut out = vec![];
        for c in &j.children {
            match c {
                JsxChild::Text { value, .. } => out.push(format!("{value:?}")),
                JsxChild::Expr { expr: Some(x), .. } => match &x.kind {
                    E::Lit(ast::Lit::Str(s)) => out.push(format!("{s:?}")),
                    k => {
                        out.push(holes.len().to_string());
                        kinds.push(if matches!(k, E::Template { .. }) {
                            KINDS[1]
                        } else {
                            KINDS[0]
                        });
                        let v = self.source(x);
                        holes.push(v);
                    }
                },
                JsxChild::Expr { .. } | JsxChild::Spread { .. } => {}
                JsxChild::Element(k) => {
                    let keyed = k.attrs.iter().any(|a| matches!(a, JsxAttr::Named { name, .. } if Self::attr_name(name) == "key"));
                    if k.name.is_none() {
                        out.extend(self.template_children(k, holes, kinds));
                    } else if Self::is_host(k) && !keyed {
                        out.push(self.host(k, holes, kinds, &mut None));
                    } else {
                        out.push(holes.len().to_string());
                        kinds.push(KINDS[0]);
                        let v = self.element(k);
                        holes.push(v);
                    }
                }
            }
        }
        out
    }
}
