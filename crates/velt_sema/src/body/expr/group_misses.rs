//! Which groups of a match may be missing, as far as its pattern is known while compiling: one that is
//! in no `?`, `*`, `{0,…}`, alternative or negative look-around took part wherever the pattern
//! matched. A read of it (`m[1]` of `/(\d+)(-(\d+))?/.exec(s)`) is the `string` TypeScript types it, and
//! nothing is kept beside a variable that holds it (`group_locals.rs`).

use std::rc::Rc;

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};

use super::object_builtins::strip_parens;
use super::regex_args::regex_literal;
use crate::body::FnCx;
use crate::hir::{self, ExprKind as H};

/// For each group, whether it may be missing.
pub(crate) type Misses = Rc<[bool]>;

impl FnCx<'_, '_> {
    /// Notes what is known of the variable named at `at`, declared as `init`: a regex, or a match of one.
    pub(in crate::body) fn note_misses(&mut self, at: Span, init: &ast::Expr) {
        let known =
            (self.regex_misses(init)).or_else(|| self.match_misses(init, &["exec", "match"]));
        match known {
            Some(m) => self.f.misses.insert(at, m),
            None => self.f.misses.remove(&at),
        };
    }

    /// Notes the same of the variable of a loop over `iter`: `for (const m of s.matchAll(re))`.
    pub(in crate::body) fn note_loop_misses(&mut self, at: Span, iter: &ast::Expr) {
        if let Some(m) = self.match_misses(iter, &["matchAll"]) {
            self.f.misses.insert(at, m);
        }
    }

    /// The groups of the match that a call of one of `methods` gives: `re.exec(s)!`, `s.match(re)`.
    fn match_misses(&self, e: &ast::Expr, methods: &[&str]) -> Option<Misses> {
        let mut e = strip_parens(e);
        while let E::NonNull(inner) = &e.kind {
            e = strip_parens(inner);
        }
        let E::Call { callee, args, .. } = &e.kind else {
            return None;
        };
        let E::Member { object, prop, .. } = &strip_parens(callee).kind else {
            return None;
        };
        if !methods.contains(&prop.name.as_str()) {
            return None;
        }
        match prop.name.as_str() {
            "exec" => self.regex_misses(object),
            _ => self.regex_misses(args.first()?),
        }
    }

    /// The groups of the regex `e`, a literal or a `const` that holds one.
    pub(super) fn regex_misses(&self, e: &ast::Expr) -> Option<Misses> {
        let e = strip_parens(e);
        if let Some((source, _)) = regex_literal(e) {
            return Some(may_miss(source).into());
        }
        let E::Ident(id) = &e.kind else {
            return None;
        };
        let (f, l) = self.peek_local(&id.name)?;
        self.known_misses(f, l)
    }

    fn known_misses(&self, f: &crate::body::Frame, l: hir::LocalId) -> Option<Misses> {
        f.misses.get(&f.locals[l.0 as usize].span).cloned()
    }

    /// May the group that `h`, a read `m[n]` of a match (`is_group_read`), gives be missing?
    pub(super) fn may_be_missing_group(&self, h: &hir::Expr) -> bool {
        let H::Call { args, .. } = &h.kind else {
            return true;
        };
        let [m, n] = args.as_slice() else {
            return true;
        };
        let Some(n) = whole(n) else {
            return true;
        };
        // The whole match.
        let Some(k) = n.checked_sub(1) else {
            return false;
        };
        let H::Local(l, _) = &crate::body::places::root_expr(m).kind else {
            return true;
        };
        let known = self.known_misses(&self.f, *l);
        known.is_none_or(|m| m.get(k as usize).copied().unwrap_or(true))
    }
}

/// The number that `h` is, converted or not.
fn whole(h: &hir::Expr) -> Option<u64> {
    match &h.kind {
        H::Lit(hir::Lit::Int(n)) => u64::try_from(n.get()).ok(),
        H::Lit(hir::Lit::Float(x)) if x.fract() == 0.0 && *x >= 0.0 => Some(*x as u64),
        H::Cast(x) => whole(x),
        _ => None,
    }
}

/// For each capturing group of a JavaScript pattern, whether it may take no part in a match.
fn may_miss(source: &str) -> Vec<bool> {
    /// A group that is open: the first group inside it, and whether it holds an alternative.
    struct Open {
        first: usize,
        /// It is a group of the match itself.
        capture: bool,
        alternatives: bool,
        negative: bool,
    }
    let b = source.as_bytes();
    let mut out: Vec<bool> = vec![];
    let mut open = vec![Open {
        first: 0,
        capture: false,
        alternatives: false,
        negative: false,
    }];
    let (mut i, mut class) = (0, false);
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'[' => class = true,
            b']' => class = false,
            b'|' if !class => {
                if let Some(o) = open.last_mut() {
                    o.alternatives = true;
                }
            }
            b'(' if !class => {
                let rest = &source[i + 1..];
                let named =
                    rest.starts_with("?<") && !rest.starts_with("?<=") && !rest.starts_with("?<!");
                let capture = named || !rest.starts_with('?');
                open.push(Open {
                    first: out.len(),
                    capture,
                    alternatives: false,
                    negative: rest.starts_with("?!") || rest.starts_with("?<!"),
                });
                if capture {
                    out.push(false);
                }
            }
            b')' if !class && open.len() > 1 => {
                if let Some(o) = open.pop() {
                    let none = matches!(b.get(i + 1), Some(b'?' | b'*'))
                        || source[i + 1..].starts_with("{0");
                    // An alternative in a capturing group leaves out what is in it, not the group.
                    let from = match none || o.negative {
                        true => o.first,
                        false => o.first + usize::from(o.capture),
                    };
                    if none || o.negative || o.alternatives {
                        out[from..].iter_mut().for_each(|m| *m = true);
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    if open.first().is_some_and(|o| o.alternatives) || open.len() > 1 {
        out.iter_mut().for_each(|m| *m = true);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::may_miss;

    #[test]
    fn groups_that_may_be_missing() {
        let of = |s: &str| -> String {
            may_miss(s)
                .iter()
                .map(|m| if *m { '?' } else { '!' })
                .collect()
        };
        assert_eq!(of(r"(\d+)-(\d+)"), "!!");
        assert_eq!(of(r"(\d+)(-(\d+))?"), "!??");
        assert_eq!(of(r"(a)*(b)+(c){0,2}(d){1,2}(e)??"), "?!?!?");
        assert_eq!(of(r"(a)|(b)"), "??");
        assert_eq!(of(r"((a)|b)(c)"), "!?!");
        assert_eq!(of(r"(?:(a)|b)(?<n>c)"), "?!");
        assert_eq!(of(r"(?!(a))(b)(?=(c))(?<!(d))(?<=(e))"), "?!!?!");
        assert_eq!(of(r"[(|](x)\((y)\)?[)]"), "!!");
        assert_eq!(of(r"(((a)))?(b)"), "???!");
        assert_eq!(of(""), "");
    }
}
