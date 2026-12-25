//! Is an edited program the one before up to places and renamed texts?
//!
//! Then a cold check of it goes the way the one before went, round by round, whatever a pass reads:
//! the facts the one before ended with are those this one ends with. A text is renamed where the
//! old one and the new one each stand nowhere else in the program, and nothing can tell them apart
//! but by comparing them with a text: a name, key, type or path would be written twice.
//!
//! The syntax trees are compared as they print themselves, without the places and the numbers of
//! the expressions ([`Piece`]).

use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHasher};
use velt_common::FileId;

/// One piece of a printed syntax tree.
#[derive(PartialEq, Debug)]
pub(super) enum Piece<'a> {
    /// A name, a number, a bracket, a separator.
    Plain(&'a str),
    /// A quoted text as printed, and whether it may be another in the same program ([`Tree::free`]).
    Text(&'a str, bool),
}

/// Walks a printed tree, with where it is in it.
pub(super) struct Tree<'a> {
    rest: &'a str,
    /// The names of the values the walk is in, each with the field it is at and, of a binary
    /// expression, whether it adds.
    pub(super) within: Vec<(&'a str, &'a str, bool)>,
    /// The name just read, which a bracket after it opens.
    name: &'a str,
}

/// What a text in one of these says is more than a value.
const SAYS_MORE: &[&str] = &[
    "Import",
    "Decorator",
    "TypeExpr",
    "TypeAlias",
    "Enum",
    "Case",
    "Generate",
    "New",
    "Jsx",
    "JsxElement",
    "JsxFragment",
    "JsxAttr",
    "Test",
];

impl<'a> Iterator for Tree<'a> {
    type Item = Piece<'a>;

    fn next(&mut self) -> Option<Piece<'a>> {
        self.rest = self.rest.trim_start();
        let c = self.rest.chars().next()?;
        let len = match c {
            '"' => quoted(self.rest),
            _ if word(c) => self.rest.find(|c| !word(c)).unwrap_or(self.rest.len()),
            _ => c.len_utf8(),
        };
        let (piece, rest) = self.rest.split_at(len);
        self.rest = rest;
        match c {
            '"' => return Some(Piece::Text(piece, self.free())),
            '{' | '(' | '[' => {
                if c != '[' && matches!(self.name, "Span" | "NodeId") {
                    let close = if c == '{' { '}' } else { ')' };
                    let end = self.rest.find(close).map_or(self.rest.len(), |i| i + 1);
                    // `Span { file: FileId(1), lo: 0, hi: 3 }`
                    self.rest = &self.rest[end..];
                    self.name = "";
                    return self.next();
                }
                self.within.push((self.name, "", false));
                self.name = "";
            }
            '}' | ')' | ']' => {
                self.within.pop();
                self.name = "";
            }
            ':' => {
                if let Some(w) = self.within.last_mut() {
                    w.1 = self.name;
                }
                self.name = "";
            }
            ',' => {
                if let Some(w) = self.within.last_mut() {
                    w.1 = "";
                }
                self.name = "";
            }
            _ if word(c) => {
                if let Some(w) = self.within.last_mut().filter(|w| w.1 == "op") {
                    w.2 = piece == "Add";
                }
                self.name = piece;
            }
            _ => self.name = "",
        }
        Some(Piece::Plain(piece))
    }
}

impl<'a> Tree<'a> {
    pub(super) fn of(rest: &'a str) -> Self {
        Tree {
            rest,
            within: vec![],
            name: "",
        }
    }

    /// Is the text here only a value: an argument of a call, or added to another?
    fn free(&self) -> bool {
        let n = self.within.len();
        // `args: [Expr { kind: Lit(Str("…")) }]`, `rhs: Expr { kind: Lit(Str("…")) }`
        let [.., (expr, "kind", _), ("Lit", ..), ("Str", ..)] = self.within[..] else {
            return false;
        };
        let given = n >= 5 && self.within[n - 4].0.is_empty() && {
            let (of, field, _) = self.within[n - 5];
            of == "Call" && field == "args"
        };
        let added = n >= 4 && {
            let (of, _, adds) = self.within[n - 4];
            of == "Binary" && adds
        };
        expr == "Expr" && (given || added) && !self.within.iter().any(|w| SAYS_MORE.contains(&w.0))
    }
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The length of the quoted text `s` starts with.
fn quoted(s: &str) -> usize {
    let mut escaped = false;
    for (i, c) in s.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return i + 1,
            _ => {}
        }
    }
    s.len()
}

/// The texts, each as before and now, that `now` has another of than `was`; `None` where the two
/// differ in more, or one doesn't parse.
fn renamed(was: &str, now: &str) -> Option<Vec<(String, String)>> {
    if was == now {
        return Some(vec![]);
    }
    let print = |s: &str| {
        let (m, d) = velt_syntax::parse_file(FileId(0), s);
        (!d.iter().any(|d| d.is_error())).then(|| format!("{m:?}"))
    };
    let (a, b) = (print(was)?, print(now)?);
    let (mut a, mut b) = (Tree::of(&a), Tree::of(&b));
    let mut out = vec![];
    loop {
        match (a.next(), b.next()) {
            (None, None) => return Some(out),
            (Some(x), Some(y)) if x == y => {}
            (Some(Piece::Text(x, true)), Some(Piece::Text(y, true))) => {
                let text = |t: &str| t[1..t.len() - 1].to_string();
                out.push((text(x), text(y)));
            }
            _ => return None,
        }
    }
}

/// Can `t` be told from another such text only by comparing them: no name of the program or of std, for
/// a space or a mark in it?
pub(super) fn telling_nothing(t: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphabetic() || matches!(c, ' ' | ',' | '.' | '!');
    t.chars().all(plain) && t.chars().any(|c| c != ' ') && t.contains([' ', ',', '.', '!'])
}

/// How often each run of letters, spaces and `,.!` stands in `texts`, its files. A text that
/// [`telling_nothing`] holds of is such a run where it is written, in quotes or between tags.
pub(super) fn runs<'a>(texts: impl Iterator<Item = &'a str>) -> FxHashMap<&'a str, u32> {
    let plain = |c: char| c.is_ascii_alphabetic() || matches!(c, ' ' | ',' | '.' | '!');
    let mut out: FxHashMap<&str, u32> = FxHashMap::default();
    for run in texts.flat_map(|t| t.split(move |c| !plain(c))) {
        if telling_nothing(run) {
            *out.entry(run).or_default() += 1;
        }
    }
    out
}

/// Is the program of the texts `now` that of the texts `was`, file by file (module docs)?
pub(super) fn same(was: &[&str], now: &[&str]) -> bool {
    let mut texts = vec![];
    if was.len() != now.len() {
        return false;
    }
    for (a, b) in was.iter().zip(now) {
        match renamed(a, b) {
            Some(r) => texts.extend(r),
            None => return false,
        }
    }
    let times = |all: &[&str], t: &str| all.iter().map(|s| s.matches(t).count()).sum::<usize>();
    texts.iter().all(|(a, b)| {
        telling_nothing(a)
            && telling_nothing(b)
            && times(was, a) == 1
            && times(now, b) == 1
            && times(was, b) == 0
            && times(now, a) == 0
    })
}

/// A program's text: the digest of each piece outside its functions' bodies; and of each body, with
/// whether it declares a type.
type Apart = (Vec<u64>, Vec<(u64, bool)>);

/// `text` in its parts; `None` where it doesn't parse.
fn apart(text: &str) -> Option<Apart> {
    let (m, d) = velt_syntax::parse_file(FileId(0), text);
    if d.iter().any(|d| d.is_error()) {
        return None;
    }
    Some(parts(&format!("{m:?}")))
}

/// The parts of the printed tree `text`.
fn parts(text: &str) -> Apart {
    let mut tree = Tree::of(text);
    let (mut outside, mut bodies) = (vec![], vec![]);
    // The body the walk is in: how deep the function is, its digest, whether it declares a type.
    let mut body: Option<(usize, FxHasher, bool)> = None;
    while let Some(p) = tree.next() {
        let x = match p {
            Piece::Plain(x) | Piece::Text(x, _) => x,
        };
        let depth = tree.within.len();
        if let Some((of, h, types)) = &mut body {
            if depth < *of || (depth == *of && x == ",") {
                bodies.push((h.finish(), *types));
                body = None;
            } else {
                x.hash(h);
                *types |= DECLARES.contains(&x);
                continue;
            }
        }
        outside.push(super::says::digest(x));
        if x == ":" {
            if let Some(("FnDecl" | "Arrow" | "InterfaceMethod", "body", _)) = tree.within.last() {
                body = Some((depth, FxHasher::default(), false));
            }
        }
    }
    (outside, bodies)
}

/// The declarations of types, whose names others may see.
const DECLARES: &[&str] = &[
    "TypeDecl",
    "InterfaceDecl",
    "EnumDecl",
    "TypeAlias",
    "ExtendDecl",
    "Augment",
    "Namespace",
];

/// Do the programs of the texts `was` and `now` differ only in bodies of functions, none of which
/// declares a type? A script's own code is the body of `main`.
pub(super) fn outside(was: &[&str], now: &[&str]) -> bool {
    was.iter().zip(now).all(|(was, now)| {
        was == now
            || apart(was).zip(apart(now)).is_some_and(|((a, x), (b, y))| {
                let bodies = |(x, y): (&(u64, bool), &(u64, bool))| x == y || !(x.1 || y.1);
                a == b && x.len() == y.len() && x.iter().zip(&y).all(bodies)
            })
    })
}

/// Has the program of the texts `now` all that the one of `was` has outside its functions' bodies, in
/// order, and besides only functions, variables and imports?
pub(super) fn more_outside(was: &[&str], now: &[&str]) -> bool {
    was.iter().zip(now).all(|(was, now)| {
        was == now
            || items(was).zip(items(now)).is_some_and(|(was, now)| {
                let mut now = now.iter();
                let mut found = |w: &Item| {
                    let new = now.by_ref();
                    // What stands between is new.
                    new.find_map(|n| match w.stays(n) {
                        true => Some(true),
                        false if n.may_be_new() => None,
                        false => Some(false),
                    }) == Some(true)
                };
                was.iter().all(&mut found) && now.all(Item::may_be_new)
            })
    })
}

/// A declaration of a module.
struct Item {
    kind: String,
    outside: Vec<u64>,
    bodies: Vec<(u64, bool)>,
}

impl Item {
    fn may_be_new(&self) -> bool {
        matches!(self.kind.as_str(), "Function" | "Var" | "Import")
            && !self.bodies.iter().any(|b| b.1)
    }

    /// Is `now` this one after an edit of bodies, or an import of more?
    fn stays(&self, now: &Item) -> bool {
        if self.kind == "Import" && now.kind == "Import" {
            let mut now = now.outside.iter();
            return self.outside.iter().all(|x| now.any(|y| x == y));
        }
        let bodies = |(x, y): (&(u64, bool), &(u64, bool))| x == y || !(x.1 || y.1);
        self.outside == now.outside
            && self.bodies.len() == now.bodies.len()
            && self.bodies.iter().zip(&now.bodies).all(bodies)
    }
}

/// The declarations of the module `text`, in order; `None` where it doesn't parse.
fn items(text: &str) -> Option<Vec<Item>> {
    let (m, d) = velt_syntax::parse_file(FileId(0), text);
    if d.iter().any(|d| d.is_error()) {
        return None;
    }
    let one = |i: &velt_syntax::ast::Item| {
        let text = format!("{i:?}");
        let (outside, bodies) = parts(&text);
        let kind = text.split_once("kind: ").map_or("", |k| k.1);
        let end = kind.find(|c| !word(c)).unwrap_or(kind.len());
        Item {
            kind: kind[..end].to_string(),
            outside,
            bodies,
        }
    };
    Some(m.items.iter().map(one).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_same(was: &str, now: &str) -> bool {
        same(&[was], &[now])
    }

    const P: &str = "function f(a: string): string { return a + \" is here\"; }\nconsole.log(f(\"some words\"), 1);\n";

    #[test]
    fn places_and_plain_texts_may_change() {
        assert!(is_same(P, P));
        assert!(is_same(
            P,
            &format!("// above\n\n{}", P.replace("{ return", "{\n  return"))
        ));
        assert!(is_same(P, &P.replace("some words", "quite other words")));
        assert!(
            is_same(P, &P.replace(" is here", " is there")),
            "a space in front"
        );
        assert!(is_same(
            &P.replace(" is here", "is here"),
            &P.replace(" is here", "is not here")
        ));
    }

    #[test]
    fn anything_else_is_another_program() {
        for (from, to) in [
            ("some words", "words"),
            ("some words", ""),
            ("some words", "some 2 words"),
            ("some words", "sóme words"),
            (", 1", ", 2"),
            ("console.log", "console.error"),
            ("return a +", "return a + a +"),
            ("(a: string)", "(a: \"x y\")"),
        ] {
            assert!(!is_same(P, &P.replace(from, to)), "{from} to {to}");
        }
    }

    #[test]
    fn a_text_that_stands_twice_or_says_more_is_kept() {
        let twice = P.replace(", 1", ", \"some words\"");
        assert!(!is_same(
            &twice,
            &twice.replacen("some words", "other words", 1)
        ));
        assert!(
            !is_same(P, &P.replace("some words", "is here")),
            "it is there already"
        );
        for says in [
            "const k = \"some words\";",
            "type T = \"some words\";",
            "const o = { a: \"some words\" };",
            "import { a } from \"some words\";",
            "if (x === \"some words\") f(x);",
            "f(new URL(\"some words\", b));",
            "enum E { A = \"some words\" }",
            "f(o[\"some words\"]);",
            "f(`some words`);",
        ] {
            assert!(
                !is_same(says, &says.replace("some words", "other words")),
                "{says}"
            );
            assert!(is_same(says, &format!("\n{says}")), "{says}");
        }
    }

    #[test]
    fn functions_and_imports_may_come_besides() {
        let p = "import { a } from \"./x\";\nexport class C { m(): void {} }\nexport function f(): void { a(); }\n";
        let more = |now: &str| more_outside(&[p], &[now]);
        assert!(more(p));
        assert!(more(&p.replace("{ a }", "{ a, b }")));
        assert!(more(&format!(
            "import {{ z }} from \"./z\";\n{p}export const k = (): void => {{}};\n"
        )));
        assert!(more(&p.replace(
            "export function",
            "function g(): void {}\nexport function"
        )));
        for (from, to) in [
            ("import { a } from \"./x\";\n", ""),
            ("{ a }", "{ b }"),
            ("m(): void {}", "m(): void {} n = 1;"),
            (
                "export function f(): void { a(); }",
                "export function g(): void { a(); }",
            ),
            ("export function", "class D {}\nexport function"),
            ("export function", "type T = string;\nexport function"),
        ] {
            assert!(!more(&p.replace(from, to)), "{from} to {to}");
        }
    }

    #[test]
    fn bodies_may_change_and_nothing_else() {
        let p = "class C { n: number = 1; m(): number { return this.n; } }\nconst f = (x: number) => x + 1;\nfunction g(): void { type T = string; }\nf(1);\n";
        let is = |from: &str, to: &str| {
            assert!(p.contains(from), "{from}");
            outside(&[p], &[&p.replace(from, to)])
        };
        assert!(is("return this.n", "const k = 2; return this.n * k"));
        assert!(is("x + 1", "{ return x; }"));
        // A script's own code is a body, `main`'s: what its functions take, they say themselves.
        assert!(is("(x: number)", "(x: string)"));
        for (from, to) in [
            ("number = 1", "number = 2"),
            ("m():", "k():"),
            ("m(): number", "m(): string"),
            ("type T = string", "type T = number"),
            ("return this.n;", "class D {}"),
        ] {
            assert!(!is(from, to), "{from} to {to}");
        }
    }
}
