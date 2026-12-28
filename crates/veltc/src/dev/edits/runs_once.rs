//! Did a save change what the program ran at its start and won't run again: the statements of `main`,
//! or a script's top-level ones? Then the program most likely restarts, which is known here before
//! anything is built, so that the next version can start while the running one still decides
//! (docs/internals/design/hot-reload.md, "Supervisor and host").
//!
//! A guess: the running version decides as it does without it. The code of a function written in
//! `main` (a server's handler) is none of these: an edit of it is swapped in.

use std::ops::Range;
use std::path::Path;

use velt_common::FileId;
use velt_syntax::ast::{self, ArrowBody, ExprKind, ItemKind};
use velt_syntax::visit::{walk_block, Visit};

use super::Snapshot;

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
    /// Does the file `root` hold other such statements now? Not where it can't be read or parsed: that is
    /// no version yet.
    pub fn is_another(&self, root: &Path) -> bool {
        std::fs::read_to_string(root).is_ok_and(|now| now != self.0 && differ(&self.0, &now))
    }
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
    let within =
        |of: &[Range<u32>], t: &Range<u32>| of.iter().any(|r| r.start <= t.start && t.end <= r.end);
    let tokens = velt_syntax::token_ranges(src).into_iter();
    let own = tokens.filter(|t| within(&ranges.of, t) && !within(&ranges.not, t));
    own.map(|t| src.get(t.start as usize..t.end as usize))
        .collect()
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
    use super::differ;

    const SERVER: &str = "import { serve } from \"http-server\";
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
    }
}
