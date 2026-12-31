//! Two parses of a file that differ in values alone ([`alike`]): texts and numbers that are others, and the places of
//! what follows them. What was made of the first, a module that rewrites changed, is given the new ones
//! ([`Alike::put`]), as making it anew would. Both go by the encoding ([`super`]), which has every field.

use rustc_hash::FxHashMap;
use velt_common::{FileId, Span};

use super::{Codec, Writer, FORMAT};
use crate::ast::{self, ExprKind, Lit};

/// A value an edit may change: that of a literal, the texts of a template, or a text between tags or of an
/// attribute.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Lit(Lit),
    Quasis(Vec<String>),
    Text(String),
}

/// What a parse has for another, where the two are alike but for it.
#[derive(Debug)]
pub struct Alike {
    file: FileId,
    /// Where a place of the first is in the second, by its start or end.
    points: FxHashMap<u32, u32>,
    /// By where it was: the value there was and the one there is.
    values: FxHashMap<Span, (Value, Value)>,
}

/// What a [`Writer`] does besides writing.
pub(super) enum Only<'a> {
    /// Leaves out the places and the values, and notes them.
    Parts(Vec<Span>, Vec<(Span, Value)>),
    /// Writes the second's. `true`: something of the first is not known in it.
    Put(&'a Alike, bool),
}

impl Writer<'_> {
    /// The place to write for `span`, if one is written.
    pub(super) fn place(&mut self, span: Span) -> Option<Span> {
        match &mut self.only {
            None => Some(span),
            Some(Only::Parts(spans, _)) => {
                spans.push(span);
                None
            }
            Some(Only::Put(alike, unknown)) => {
                let now = alike.place(span);
                *unknown |= now.is_none();
                Some(now.unwrap_or(span))
            }
        }
    }

    /// What to write for the expression `kind` at `span` if that is another value.
    pub(super) fn other_value(&mut self, kind: &ExprKind, span: Span) -> Option<ExprKind> {
        self.only.as_ref()?;
        let value = match kind {
            ExprKind::Lit(l @ (Lit::Int { .. } | Lit::Float { .. } | Lit::Str(_))) => {
                Value::Lit(l.clone())
            }
            ExprKind::Template { quasis, .. } => Value::Quasis(quasis.clone()),
            _ => return None,
        };
        let now = self.value(span, value)?;
        Some(match (now, kind) {
            (Value::Lit(l), _) => ExprKind::Lit(l),
            (Value::Quasis(quasis), ExprKind::Template { exprs, .. }) => ExprKind::Template {
                quasis,
                exprs: exprs.clone(),
            },
            _ => return None,
        })
    }

    /// Writes the text between tags or of an attribute at `span`.
    pub(super) fn text(&mut self, value: &str, span: Span) {
        match self.value(span, Value::Text(value.to_string())) {
            Some(Value::Text(now)) => now.enc(self),
            _ => value.to_string().enc(self),
        }
    }

    /// The value to write at `span` for `was`, if another is: what is of its kind and says nothing where the
    /// values are noted.
    fn value(&mut self, span: Span, was: Value) -> Option<Value> {
        match self.only.as_mut()? {
            Only::Parts(_, values) => {
                let nothing = match &was {
                    // (Its suffix tells its type.)
                    Value::Lit(Lit::Int { suffix, .. }) => Value::Lit(Lit::Int {
                        value: 0u128.into(),
                        suffix: suffix.clone(),
                    }),
                    Value::Lit(Lit::Float { suffix, .. }) => Value::Lit(Lit::Float {
                        value: 0.0,
                        suffix: suffix.clone(),
                    }),
                    Value::Lit(_) => Value::Lit(Lit::Str(String::new())),
                    Value::Quasis(all) => Value::Quasis(vec![String::new(); all.len()]),
                    Value::Text(_) => Value::Text(String::new()),
                };
                values.push((span, was));
                Some(nothing)
            }
            Only::Put(alike, unknown) => {
                let (before, now) = alike.values.get(&span)?;
                *unknown |= *before != was;
                Some(now.clone())
            }
        }
    }
}

/// What `new` has for `old`, both parsed from the file `file`, if they are alike but for values.
pub fn alike(old: &ast::Module, new: &ast::Module, file: FileId) -> Option<Alike> {
    let parts = |m: &ast::Module| {
        let mut w = writer(file, Only::Parts(vec![], vec![]));
        m.enc(&mut w);
        match w.only {
            Some(Only::Parts(spans, values)) => (w.out, spans, values),
            _ => (w.out, vec![], vec![]),
        }
    };
    let ((shape, spans, was), (now_shape, now_spans, now)) = (parts(old), parts(new));
    if shape != now_shape || spans.len() != now_spans.len() || was.len() != now.len() {
        return None;
    }
    let mut out = Alike {
        file,
        points: FxHashMap::default(),
        values: FxHashMap::default(),
    };
    for (a, b) in spans.iter().zip(&now_spans) {
        if a.file != file || b.file != file {
            match a == b {
                true => continue,
                false => return None,
            }
        }
        for (x, y) in [(a.lo, b.lo), (a.hi, b.hi)] {
            if *out.points.entry(x).or_insert(y) != y {
                return None;
            }
        }
    }
    for ((at, a), (_, b)) in was.into_iter().zip(now) {
        let new = (a, b);
        match out.values.get(&at) {
            Some(had) if *had != new => return None,
            _ => _ = out.values.insert(at, new),
        }
    }
    out.values.retain(|_, (a, b)| a != b);
    Some(out)
}

/// Where everything in `m`, parsed from the file `file`, starts, and where it ends: each offset once, in order.
pub(crate) fn places(m: &ast::Module, file: FileId) -> [Vec<u32>; 2] {
    let mut w = writer(file, Only::Parts(vec![], vec![]));
    m.enc(&mut w);
    let Some(Only::Parts(spans, _)) = w.only else {
        return [vec![], vec![]];
    };
    let own = (spans.iter()).filter(|s| s.file == file && s.lo < s.hi);
    let (mut starts, mut ends): (Vec<u32>, Vec<u32>) = own.map(|s| (s.lo, s.hi)).unzip();
    for places in [&mut starts, &mut ends] {
        places.sort_unstable();
        places.dedup();
    }
    [starts, ends]
}

fn writer(file: FileId, only: Only<'_>) -> Writer<'_> {
    Writer {
        out: Vec::with_capacity(4096),
        file,
        foreign: None,
        only: Some(only),
    }
}

impl Alike {
    /// The values that are others: where each was, what it was and what it is.
    pub fn values(&self) -> impl Iterator<Item = (Span, &Value, &Value)> {
        (self.values.iter()).map(|(at, (was, now))| (*at, was, now))
    }

    /// Where the place `span` of the first is in the second.
    fn place(&self, span: Span) -> Option<Span> {
        if span.file != self.file || span == Span::DUMMY {
            return Some(span);
        }
        let (lo, hi) = (*self.points.get(&span.lo)?, *self.points.get(&span.hi)?);
        Some(Span { lo, hi, ..span })
    }

    /// `of`, a module made of the first parse, as it is made of the second. `None`: it has a place that is none of
    /// the parse's, or another value where one changed.
    pub fn put(&self, of: &ast::Module) -> Option<ast::Module> {
        let mut w = writer(self.file, Only::Put(self, false));
        of.enc(&mut w);
        if matches!(w.only, Some(Only::Put(_, true))) {
            return None;
        }
        let bytes = [&FORMAT[..], &w.out].concat();
        super::decode_module(&bytes, self.file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: FileId = FileId(3);

    fn parse(src: &str) -> ast::Module {
        let (m, diags) = crate::parse_file(FILE, src);
        assert!(diags.is_empty(), "{diags:?}");
        m
    }

    const SRC: &str = "const n = 10;
function f(a: number = 2): string { return `at ${a} of ${n}` + \"text\"; }
const u = 5i32, all = [\"x\", \"y\"], o = { k: \"v\", [\"c\"]: 1.5 };
f(3);
";

    fn debug(m: &ast::Module) -> String {
        format!("{m:?}")
    }

    /// The first parse, given what the second has, is the second.
    #[test]
    fn a_parse_given_the_values_of_another_is_the_other() {
        let old = parse(SRC);
        for (from, to) in [
            ("10", "123456"),
            ("= 2", "= 0.5"),
            ("at ", "it is at "),
            ("\"text\"", "\"\""),
            ("5i32", "7i32"),
            ("\"v\"", "\"another\""),
            ("f(3)", "f(33)"),
        ] {
            let new = parse(&SRC.replacen(from, to, 1));
            let a = alike(&old, &new, FILE);
            if from == "= 2" {
                assert!(a.is_none(), "a number of another kind");
                continue;
            }
            let a = a.unwrap_or_else(|| panic!("{to}"));
            assert_eq!(a.values().count(), 1, "{to}");
            let put = a.put(&old).unwrap_or_else(|| panic!("{to}"));
            assert_eq!(debug(&put), debug(&new), "{to}");
        }
    }

    #[test]
    fn what_differs_in_more_than_values_is_not_alike() {
        let old = parse(SRC);
        for (from, to) in [
            ("const n", "const m"),
            ("k:", "kk:"),
            ("5i32", "5i64"),
            ("[\"x\", ", "["),
            ("f(3)", "f(+3)"),
            ("a: number", "a: string"),
        ] {
            assert!(
                alike(&old, &parse(&SRC.replacen(from, to, 1)), FILE).is_none(),
                "{to}"
            );
        }
    }

    /// What a rewrite made at a place of its own, or of a value, is not known.
    #[test]
    fn a_module_with_what_the_parse_has_not_is_refused() {
        let old = parse(SRC);
        let a = alike(&old, &parse(&SRC.replace("10", "1000")), FILE).expect("alike");
        let mut other = parse(SRC);
        other.items[1].span.lo += 1;
        assert!(a.put(&other).is_none(), "another place");
        assert!(
            a.put(&parse(&SRC.replace("10", "11"))).is_none(),
            "another value"
        );
        // A copy at the same place gets it as well.
        let mut twice = parse(SRC);
        twice.items.push(twice.items[0].clone());
        let put = a.put(&twice).expect("known");
        assert_eq!(debug(&put).matches("1000").count(), 2);
    }
}
