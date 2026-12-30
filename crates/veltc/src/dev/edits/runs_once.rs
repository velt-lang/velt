//! Did a save change what the program ran at its start and won't run again: the statements of `main`,
//! or a script's top-level ones? Then the program most likely restarts, which is known here before
//! anything is built, so that the next version can start while the running one still decides
//! (docs/internals/design/hot-reload.md, "Supervisor and host").
//!
//! A guess: the running version decides as it does without it. The code of a function written in
//! `main` (a server's handler) is none of these: an edit of it is swapped in.
//!
//! Nor is it worth it for an edit of `main`'s body alone: the running version tells that restart in a
//! fraction of a second, from the check it keeps, and two builds at once take back what starting sooner
//! gains (bench/reload/RESULTS.md). It is for a save that changes something else too, or a script's
//! statements: such a version is built whole before it is known to restart.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use velt_common::FileId;
use velt_syntax::ast::{self, ArrowBody, ExprKind, ItemKind};
use velt_syntax::visit::{walk_block, Visit};

use super::{located, File, Snapshot};

/// The root module of the version that runs, as it was when that version was made.
pub struct Start(String);

impl Snapshot {
    /// The root module's text, whose file is `root`.
    pub fn start(&self, root: &Path) -> Option<Start> {
        // (The loader may name it by its real path.)
        let real = || std::fs::canonicalize(root).ok();
        let file = (self.files.get(root)).or_else(|| self.files.get(&real()?))?;
        Some(Start(file.src.clone()))
    }
}

impl Start {
    /// Does the file `root` hold other such statements now, and something else that changed? Not where it
    /// can't be read or parsed: that is no version yet.
    pub fn is_another(&self, root: &Path) -> bool {
        std::fs::read_to_string(root)
            .is_ok_and(|now| now != self.0 && !only_bodies(&self.0, &now) && differ(&self.0, &now))
    }
}

/// Did only the bodies of functions change, which the kept check answers for?
fn only_bodies(was: &str, now: &str) -> bool {
    let of = |src: &str| Snapshot {
        files: [(PathBuf::new(), Arc::new(File::of(src)))].into(),
        others: vec![],
    };
    located(&of(was), &of(now)).is_ok()
}

fn differ(was: &str, now: &str) -> bool {
    matches!((start(was), start(now)), (Some(was), Some(now)) if was != now)
}

/// The tokens of the statements that run once in the root module `src`; `None` if it has errors.
fn start(src: &str) -> Option<Vec<&str>> {
    let (module, diags) = velt_syntax::parse_file(FileId(0), src);
    if diags.iter().any(|d| d.is_error()) {
        return None;
    }
    let mut ranges = Ranges::default();
    for item in &module.items {
        let ItemKind::Function(f) = &item.kind else {
            continue;
        };
        if f.sig.name.name == "main" || velt_syntax::is_script_main(&f.sig.name) {
            ranges.of.extend(f.body.stmts.iter().map(|s| range(s.span)));
            walk_block(&f.body, &mut ranges);
        }
    }
    ranges.of.sort_by_key(|r| r.start);
    ranges.not.sort_by_key(|r| r.start);
    let (mut of, mut not) = (Within::new(&ranges.of), Within::new(&ranges.not));
    let tokens = velt_syntax::token_ranges(src).into_iter();
    // (Both are asked of each token: they go on with it.)
    let own = tokens.filter(|t| of.has(t) & !not.has(t));
    own.map(|t| src.get(t.start as usize..t.end as usize))
        .collect()
}

/// Whether ranges, in order of their starts and each in another or apart from it, have a token; asked of
/// tokens in order, so that all of them take one walk.
struct Within<'a> {
    left: std::slice::Iter<'a, Range<u32>>,
    /// The end of those that began.
    end: u32,
}

impl<'a> Within<'a> {
    fn new(ranges: &'a [Range<u32>]) -> Within<'a> {
        Within {
            left: ranges.iter(),
            end: 0,
        }
    }

    fn has(&mut self, token: &Range<u32>) -> bool {
        while let Some(r) = self
            .left
            .as_slice()
            .first()
            .filter(|r| r.start <= token.start)
        {
            self.end = self.end.max(r.end);
            self.left.next();
        }
        token.end <= self.end
    }
}

fn range(span: velt_common::Span) -> Range<u32> {
    span.lo..span.hi
}

#[derive(Default)]
struct Ranges {
    of: Vec<Range<u32>>,
    /// The bodies of the functions written in them.
    not: Vec<Range<u32>>,
}

impl<'a> Visit<'a> for Ranges {
    fn function(&mut self, _: &'a ast::FnSig, body: &'a ast::Block) {
        self.not.push(range(body.span));
    }
    fn expr(&mut self, e: &'a ast::Expr) {
        if let ExprKind::Arrow { body, .. } = &e.kind {
            self.not.push(range(match body {
                ArrowBody::Block(b) => b.span,
                ArrowBody::Expr(e) => e.span,
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{differ, only_bodies};

    const SERVER: &str = "import { serve } from \"velt/net/http/server\";
function greet(): string { return \"hi\"; }
async function main() {
  const hits = shared(0);
  await serve({ port: 8080 }, async (req) => {
    hits.add(1);
    return new Response(greet());
  });
  console.log(\"up\");
}
";

    #[test]
    fn only_what_ran_at_the_start_counts() {
        let edited = |from: &str, to: &str| {
            assert!(SERVER.contains(from), "{from}");
            differ(SERVER, &SERVER.replace(from, to))
        };
        assert!(edited("\"up\"", "\"ready\""));
        assert!(edited("port: 8080", "port: 8081"));
        assert!(edited("  console.log(\"up\");\n", ""));
        // The handler's code, another function's, a class, a comment and blanks are not.
        assert!(!edited("hits.add(1)", "hits.add(2)"));
        assert!(!edited("\"hi\"", "\"hello\""));
        assert!(!edited(
            "async function main",
            "class A {}\nasync function main"
        ));
        assert!(!edited(
            "console.log(\"up\")",
            "/* now */  console.log( \"up\" )"
        ));
        // Half a save.
        assert!(!edited("\"up\");\n}", "\"up\""));
    }

    #[test]
    fn a_script_s_statements_run_once_too() {
        let script = "const twice = (n: number) => n * 2;\nconsole.log(twice(2));\n";
        assert!(differ(script, &script.replace("twice(2)", "twice(3)")));
        assert!(!differ(script, &script.replace("n * 2", "n * 3")));
        assert!(!only_bodies(
            script,
            &script.replace("twice(2)", "twice(3)")
        ));
    }

    #[test]
    fn main_s_body_alone_is_told_without_it() {
        let main = SERVER.replace("\"up\"", "\"ready\"");
        assert!(only_bodies(SERVER, &main));
        let more = main.replace("async function main", "class A {}\nasync function main");
        assert!(!only_bodies(SERVER, &more) && differ(SERVER, &more));
    }

    /// The parser adds an import for a `using` or an `import.meta` of `main`: the first of them is more
    /// than its body, which the kept check doesn't answer for. Beside one, another edit of `main` is not.
    #[test]
    fn an_item_of_the_parsers_own_is_more_than_a_body() {
        let using =
            "  using d = { [Symbol.dispose]() { console.log(1); } };\n  console.log(\"up\");\n";
        for own in [using, "  console.log(import.meta.main);\n"] {
            let with = SERVER.replace("  console.log(\"up\");\n", own);
            assert!(
                differ(SERVER, &with) && !only_bodies(SERVER, &with),
                "{own}"
            );
            let after = with.replace("8080", "8081");
            assert!(differ(&with, &after) && only_bodies(&with, &after), "{own}");
        }
    }
}
