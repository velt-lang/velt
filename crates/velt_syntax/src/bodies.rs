//! The code of a top-level declaration that can change without changing the declaration: the
//! bodies of a function, of a type's constructor and methods, and of the initializer of a `const`, a
//! `let` or a static field: all of one that makes its value (`const CARD = { gap: 5 }`,
//! `const App = component(() => { … })`) or has no function literal (`const GAP = 5`), of any other
//! the function literals in it.
//! `velt dev` tells an edit of these from any other, and leaves room for it
//! (docs/internals/design/dev-warm-front-end.md).

use velt_common::Span;

use crate::ast::{self, ArrowBody, ExprKind, ItemKind};
use crate::visit::{walk_expr, Visit};

/// What a [`Body`] belongs to.
#[derive(Clone, Copy, Debug)]
pub enum Owner<'a> {
    /// The top-level function itself.
    Function(&'a ast::FnDecl),
    /// The type's constructor.
    Constructor,
    Method(&'a ast::Method),
    /// The initializer of the top-level variable of this name.
    Variable(&'a ast::Ident),
    /// The initializer of this static field.
    Static(&'a ast::Field),
}

/// One body.
#[derive(Clone, Copy, Debug)]
pub struct Body<'a> {
    pub of: Owner<'a>,
    /// Where it is: a block with its braces, or an arrow's expression.
    pub span: Span,
    /// The offset in it, or at its end, where blanks change nothing: before a block's closing
    /// brace, after an expression.
    pub room_at: u32,
    /// It is a constant's value that the code naming the constant may hold a copy of: a literal, a
    /// list, a name, or what is computed of these. (That of one that makes its value it asks for.)
    pub copied: bool,
}

/// Where the names in braces of the import `item` of the source `src` are (`a, b as c` of
/// `import d, { a, b as c } from "m"`): the offsets after the opening brace and of the closing one, before
/// which blanks change nothing. `None` for any other item, a list of exports among them, and one written
/// with a brace or a comment where it can't be told.
pub fn import_list(src: &str, item: &ast::Item) -> Option<(u32, u32)> {
    let ItemKind::Import(import) = &item.kind else {
        return None;
    };
    if item.exported || import.from.is_empty() || crate::is_synthesized_import(import) {
        return None;
    }
    let lo = item.span.lo as usize;
    let text = src.get(lo..import.from_span.lo as usize)?;
    let list = (text.trim_end_matches(['"', '\'', '`']).trim_end())
        .strip_suffix("from")?
        .trim_end()
        .strip_suffix('}')?;
    let open = list.find('{')? + 1;
    let whole = !list[open..].contains(['{', '}']);
    (whole && text.starts_with("import")).then_some(((lo + open) as u32, (lo + list.len()) as u32))
}

/// The bodies of `item` of the source `src`, in source order. A body the parser recovered or made
/// itself, which is not in the source as it says, is left out.
pub fn bodies<'a>(src: &str, item: &'a ast::Item) -> Vec<Body<'a>> {
    let mut out = vec![];
    let mut block = |of: Owner<'a>, span: Span| {
        let text = src.get(span.lo as usize..span.hi as usize);
        if text.is_some_and(|t| t.len() > 1 && t.starts_with('{') && t.ends_with('}')) {
            let room_at = span.hi - 1;
            out.push(Body {
                of,
                span,
                room_at,
                copied: false,
            });
        }
    };
    match &item.kind {
        ItemKind::Function(f) => block(Owner::Function(f), f.body.span),
        ItemKind::Class(t) | ItemKind::Struct(t) => {
            if let Some(c) = &t.constructor {
                block(Owner::Constructor, c.body.span);
            }
            for m in &t.methods {
                block(Owner::Method(m), m.decl.body.span);
            }
            for f in t.fields.iter().filter(|f| f.is_static) {
                if let Some(e) = &f.default {
                    literals(src, Owner::Static(f), e, &mut out);
                }
            }
        }
        ItemKind::Var(v) => {
            if let (ast::PatternKind::Ident(name), Some(e)) = (&v.pattern.kind, &v.init) {
                literals(src, Owner::Variable(name), e, &mut out);
            }
        }
        _ => {}
    }
    out.sort_by_key(|b| b.span.lo);
    out
}

/// Is the initializer `e` an object or a call, whose value the code that uses the variable doesn't
/// hold a copy of? (One the check knows the value of is no call in the end: `Symbol("a")`.)
pub fn is_made(mut e: &ast::Expr) -> bool {
    while let ExprKind::Paren(x) | ExprKind::NonNull(x) | ExprKind::Cast { expr: x, .. } = &e.kind {
        e = x;
    }
    matches!(
        &e.kind,
        ExprKind::Object(_)
            | ExprKind::StructLit { .. }
            | ExprKind::New { .. }
            | ExprKind::Call { .. }
    )
}

/// The bodies of the function literals in `e`, each before those in it, and whether it is a block.
fn function_literals(e: &ast::Expr) -> Vec<(Span, bool)> {
    struct Literals(Vec<(Span, bool)>);
    impl<'a> Visit<'a> for Literals {
        fn function(&mut self, _: &'a ast::FnSig, body: &'a ast::Block) {
            self.0.push((body.span, true));
        }
        fn expr(&mut self, e: &'a ast::Expr) {
            if let ExprKind::Arrow { body, .. } = &e.kind {
                self.0.push(match body {
                    ArrowBody::Block(b) => (b.span, true),
                    ArrowBody::Expr(e) => (e.span, false),
                });
            }
        }
    }
    let mut found = Literals(vec![]);
    walk_expr(e, &mut found);
    let mut found = found.0;
    found.sort_by_key(|(s, _)| (s.lo, std::cmp::Reverse(s.hi)));
    found
}

/// The text of `item` without the bodies of functions in it: what it says of a constant's value, of
/// a type or of a class's fields.
pub fn outline(src: &str, item: &ast::Item) -> String {
    let mut inner: Vec<Span> = vec![];
    match &item.kind {
        ItemKind::Function(f) => inner.push(f.body.span),
        ItemKind::Class(t) | ItemKind::Struct(t) => {
            inner.extend(t.constructor.iter().map(|c| c.body.span));
            inner.extend(t.methods.iter().map(|m| m.decl.body.span));
            for e in t.fields.iter().filter_map(|f| f.default.as_ref()) {
                inner.extend(function_literals(e).iter().map(|(s, _)| *s));
            }
        }
        ItemKind::Var(ast::VarDecl { init: Some(e), .. }) => {
            inner.extend(function_literals(e).iter().map(|(s, _)| *s));
        }
        _ => {}
    }
    inner.sort_by_key(|s| (s.lo, std::cmp::Reverse(s.hi)));
    let (mut at, end) = (item.span.lo, item.span.hi);
    let mut out = String::new();
    let mut add = |lo: u32, hi: u32| out.push_str(src.get(lo as usize..hi as usize).unwrap_or(""));
    for s in inner {
        // One the parser made or recovered may be nowhere in the item.
        if s.lo >= at && s.lo < s.hi && s.hi <= end {
            add(at, s.lo);
            at = s.hi;
        }
    }
    add(at, end);
    out
}

/// The body or bodies of the initializer `e` (module docs): it, or the outermost function literals
/// in it.
fn literals<'a>(src: &str, of: Owner<'a>, e: &'a ast::Expr, out: &mut Vec<Body<'a>>) {
    let found = function_literals(e);
    let made = is_made(e);
    if made || found.is_empty() {
        let text = src.get(e.span.lo as usize..e.span.hi as usize);
        if text.is_some_and(|t| !t.is_empty()) {
            out.push(Body {
                of,
                span: e.span,
                room_at: e.span.hi,
                copied: !made,
            });
        }
        return;
    }
    let mut end = 0;
    for (span, is_block) in found {
        let Some(text) = src.get(span.lo as usize..span.hi as usize) else {
            continue;
        };
        // Inside the one before, or not in the initializer.
        if span.lo < end || span.lo < e.span.lo || span.hi > e.span.hi || text.is_empty() {
            continue;
        }
        let braces = text.len() > 1 && text.starts_with('{') && text.ends_with('}');
        if is_block && !braces {
            continue;
        }
        end = span.hi;
        let room_at = span.hi - u32::from(is_block);
        out.push(Body {
            of,
            span,
            room_at,
            copied: false,
        });
    }
}

/// Where blanks change nothing in the bodies `of` of the module `m`, parsed from `src`, in source order: before a line
/// that begins with a part of the code, an operator before one or the brackets that end one (none in a text over
/// several lines or a comment does), and before a statement
/// that follows another one or a brace on its line.
pub fn starts(src: &str, m: &ast::Module, of: &[Body]) -> Vec<u32> {
    struct Statements(rustc_hash::FxHashSet<u32>);
    impl<'a> Visit<'a> for Statements {
        fn stmt(&mut self, s: &'a ast::Stmt) {
            self.0.insert(s.span.lo);
        }
    }
    let mut found = Statements(Default::default());
    crate::visit::walk_module(m, &mut found);
    let mut inside: Vec<(u32, u32)> = of.iter().map(|b| (b.span.lo, b.room_at)).collect();
    inside.sort_unstable();
    let [code, ends] = crate::codec::places(m, m.span.file);
    // The line `at` is in, up to it: where its first character is, and it from there on.
    let lead = |at: u32| {
        let before = src.get(..at as usize)?;
        let line = &before[before.rfind('\n').map_or(0, |n| n + 1)..];
        let lead = line.trim_start_matches([' ', '\t']);
        Some((at - lead.len() as u32, lead))
    };
    let of_code = code.into_iter().filter_map(|at| {
        let (first, lead) = lead(at)?;
        // A line may begin with what leads to the first part of the code in it: `.map(`, `&& a`, `: b`.
        // (In a template that is `${`, and what is before it is text.)
        if lead.chars().all(|c| " .?:&|+-=<>,()[]!".contains(c)) {
            return Some(first);
        }
        let before = src.get(..at as usize)?.trim_end_matches([' ', '\t']);
        (before.ends_with(['{', '}', ';']) && found.0.contains(&at)).then_some(at)
    });
    // `});`, `/>`, `</view>`
    let of_ends = ends.into_iter().filter_map(|end| {
        let (first, lead) = lead(end - 1)?;
        let rest = match src.as_bytes().get(end as usize - 1)? {
            b'}' | b')' | b']' => lead.trim_start_matches([' ', '}', ')', ']', ',', ';']),
            b'>' if lead == "/" => "",
            b'>' => lead
                .strip_prefix("</")?
                .trim_start_matches(|c: char| c.is_alphanumeric() || "_.-:".contains(c)),
            _ => return None,
        };
        rest.is_empty().then_some(first)
    });
    let mut starts: Vec<u32> = of_code.chain(of_ends).collect();
    starts.sort_unstable();
    starts.dedup();
    starts.retain(|&at| {
        let next = inside.partition_point(|b| b.0 < at);
        next > 0 && at < inside[next - 1].1
    });
    starts
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_common::FileId;

    #[test]
    fn an_outline_has_no_function_bodies() {
        let src = "function f(a = 1): number { return 1; }
class C { x = 2; static on = [() => { g(); }]; constructor() { } get v(): number { return 2; } }
const App = component({ a: [3], b: (n: number) => { const h = () => 4; }, c: () => 5 }, K);
const GAP = 6;
enum E { A = 7 }
";
        let (module, diags) = crate::parse_file(FileId(0), src);
        assert!(diags.is_empty(), "{diags:?}");
        let lines = [
            "function f(a = 1): number ",
            "class C { x = 2; static on = [() => ]; constructor()  get v(): number  }",
            "const App = component({ a: [3], b: (n: number) => , c: () =>  }, K);",
            "const GAP = 6;",
            "enum E { A = 7 }",
        ];
        let found: Vec<String> = module.items.iter().map(|i| outline(src, i)).collect();
        assert_eq!(found, lines);
    }

    #[test]
    fn where_the_code_in_bodies_starts() {
        let src = "function f(): void { a(); if (b) c(); else { d(); }
  const e = () => { g(); };
  /* no
  part */ z(
    1,
    `one
  two ${
    three} `);
}
export const w = wrap(() => { h(`x${(() => { i(); return 1; })()}`); });
export const page = card(
  <view a=\"5\"
    on={() => { k(); }}>
    six
    <b>7</b>
    {eight}
  </view>,
  9
    .fixed()
    + `
    - ${ten}`);
j();
";
        let opts = crate::ParseOptions::default();
        let parsed = crate::parse_with(FileId(0), src, &opts);
        let m = &parsed.module;
        let all: Vec<Body> = m.items.iter().flat_map(|i| bodies(src, i)).collect();
        let mut found = String::new();
        for at in starts(src, m, &all) {
            let rest = &src[at as usize..];
            found.push_str(rest.split(['(', ' ', '\n', ',', '}', ']']).next().unwrap());
            found.push(' ');
        }
        assert_eq!(
            found,
            "a if d const g 1 `one three h i return <view on={ k <b>7</b> {eight </view> 9 .fixed + ",
            "{:?}",
            parsed.diags
        );
    }

    #[test]
    fn the_bodies_of_each_kind_of_declaration() {
        let src = "function f(): number { return 1; }
class C {
  static make = (n: number) => { return n; };
  x = () => 1;
  constructor() { }
  get v(): number { return 2; }
}
const a = [(e: number) => e + 1, () => { const g = () => { }; g(); }, () => (2)];
const w = wrap({ on: () => 1 }, 2);
const o = ({ gap: 1 } as Gap);
const b = 5;
let c = function* () { yield 1; };
";
        let (module, diags) = crate::parse_file(FileId(0), src);
        assert!(diags.is_empty(), "{diags:?}");
        let mut found = vec![];
        for item in &module.items {
            for b in bodies(src, item) {
                let text = &src[b.span.lo as usize..b.span.hi as usize];
                let rest = &src[b.room_at as usize..b.span.hi as usize];
                assert_eq!(rest, if text.starts_with("{ ") { "}" } else { "" });
                found.push(text);
            }
        }
        let all = [
            "{ return 1; }",
            "{ return n; }",
            "{ }",
            "{ return 2; }",
            "e + 1",
            "{ const g = () => { }; g(); }",
            "(2)",
            "wrap({ on: () => 1 }, 2)",
            "({ gap: 1 } as Gap)",
            "5",
            "{ yield 1; }",
        ];
        assert_eq!(found, all);
    }

    #[test]
    fn the_names_of_an_import() {
        let src = "import { a, b as c } from \"./m\";
import d, {
  type e, // Last.
} from './m'
import {} from \"./m\";
import * as all from \"./m\";
import \"./m\";
import f from \"./m\";
import { g /* } */ } from \"./m\";
export { h } from \"./m\";
export { a };
";
        let (module, diags) = crate::parse_file(FileId(0), src);
        assert!(diags.is_empty(), "{diags:?}");
        let lists = module.items.iter().map(|i| import_list(src, i));
        let lists: Vec<Option<&str>> = lists
            .map(|l| l.map(|(lo, hi)| &src[lo as usize..hi as usize]))
            .collect();
        let mut expected = vec![None; 9];
        expected[0] = Some(" a, b as c ");
        expected[1] = Some("\n  type e, // Last.\n");
        expected[2] = Some("");
        assert_eq!(lists, expected);
    }
}
