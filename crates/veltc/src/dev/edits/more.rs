//! Functions added after all that is in a file: a warm reload checks them as edited ones, in the check that is
//! kept without them (docs/internals/design/dev-warm-front-end.md "A function more").

use std::path::PathBuf;
use std::sync::Arc;

use crate::driver::MORE;

use super::{Def, File, Snapshot};

/// The names of the functions `b` has after all that `a` has, where these are all it has more.
pub(super) fn functions(a: &File, b: &File) -> Option<Vec<String>> {
    if b.defs.len() <= a.defs.len() || !(a.script.is_empty() && b.script.is_empty()) {
        return None;
    }
    let more = &b.defs[a.defs.len()..];
    let function = |d: &Def| {
        let start = d
            .shape
            .trim_start_matches("export ")
            .trim_start_matches("async ");
        start.starts_with("function ")
            && d.bodies.len() == 1
            && d.name != "main"
            // (A decorated parameter.)
            && !d.shape.contains('@')
    };
    let ends = |f: &File| f.rest.trim_end_matches('\u{0}').to_string();
    (more.iter().all(function) && ends(a) == ends(b))
        .then(|| more.iter().map(|d| d.name.clone()).collect())
}

/// Why one of the functions more in `found` ([`MORE`]) needs a cold check: its file in `base`, the version whose
/// check is kept, has its name already.
pub(super) fn has_no_name_used(base: &Snapshot, found: &[(PathBuf, String)]) -> Result<(), String> {
    for (path, name) in found {
        let Some(name) = name.strip_prefix(MORE) else {
            continue;
        };
        if base.files.get(path).is_some_and(|f| f.names(name)) {
            return Err(format!(
                "{}: the new `{name}` has a name used there",
                path.display()
            ));
        }
    }
    Ok(())
}

impl File {
    /// Is `name` a word of its own in this file's code, not a member's name? Code that means something else
    /// by it (a global of the language, a tag, what it exports) would mean a function of that name.
    fn names(&self, name: &str) -> bool {
        let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
        let has = |text: &str| {
            text.match_indices(name).any(|(at, _)| {
                let before = text[..at].chars().next_back();
                let member = before == Some('.') && !text[..at].ends_with("...");
                !member && !before.is_some_and(word) && !text[at + name.len()..].starts_with(word)
            })
        };
        let of = |d: &Def| has(&d.shape) || d.bodies.iter().any(|b| has(&b.text));
        has(&self.rest) || self.defs.iter().any(of)
    }
}

impl Snapshot {
    /// This version without the functions its files have more than those of `base` ([`functions`]), and
    /// their names, each with its file: a check that starts from `base` made them itself, and the next save may
    /// have others in their place, or none.
    pub(super) fn without_more(&self, base: &Snapshot) -> (Snapshot, Vec<(PathBuf, String)>) {
        let (mut out, mut gone) = (self.clone(), vec![]);
        for (path, file) in &mut out.files {
            let Some(was) = base.files.get(path).filter(|f| !Arc::ptr_eq(f, file)) else {
                continue;
            };
            if let Some(more) = functions(was, file) {
                gone.extend(more.iter().map(|n| (path.clone(), format!("{MORE}{n}"))));
                let file = Arc::make_mut(file);
                file.defs.truncate(was.defs.len());
                file.rest.clone_from(&was.rest);
            }
        }
        gone.sort();
        (out, gone)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::super::{located, located_since, Snapshot};
    use crate::driver::PLACES;

    const V1: &str = "import { helper } from \"./util\";
class User {
  greet(): string { return helper(); }
}
function twice(n: number): number {
  return n * 2;
}
";

    #[test]
    fn functions_at_the_end_are_told_apart_from_other_definitions() {
        let of = |text: &str| Snapshot::of([(Path::new("main.velt"), text)]);
        let since = |last: Option<&str>, now: &str| {
            let last = last.map(|l| of(&format!("{V1}{l}")));
            located_since(&of(V1), last.as_ref(), &of(&format!("{V1}{now}"))).map(|found| {
                found
                    .into_iter()
                    .map(|(_, n)| n)
                    .filter(|n| n != PLACES)
                    .collect::<Vec<_>>()
            })
        };
        let (f, g) = (
            "function f(n: number) { return n; }\n",
            "export async function g() {}\n",
        );
        assert_eq!(since(None, f), Ok(vec!["+f".to_string()]));
        assert_eq!(
            since(None, &format!("{f}// It.\n{g}")).map(|n| n.len()),
            Ok(2)
        );
        // Its body and its signature are its own while the kept check is without it, and it may go.
        let other = "function f(n: number, m = 1) { return n + m; }\n";
        assert_eq!(since(Some(f), other), Ok(vec!["+f".to_string()]));
        assert_eq!(
            since(Some(f), g),
            Ok(vec!["+g".to_string(), "+f".to_string()])
        );
        assert_eq!(since(Some(f), ""), Ok(vec!["+f".to_string()]));
        for cold in [
            "function main() {}\n",
            "export default function f() {}\n",
            "class F {}\n",
            "const f = 1;\n",
            "function* f() {}\n",
            "console.log(1);\n",
            // Names the file has: a type, an import, a parameter.
            "function User() {}\n",
            "function helper() {}\n",
            "function n() {}\n",
        ] {
            assert!(since(None, cold).is_err(), "{cold}");
        }
        // In the middle.
        let middle = V1.replacen("function twice", &format!("{f}function twice"), 1);
        assert!(located(&of(V1), &of(&middle)).is_err());
    }
}
