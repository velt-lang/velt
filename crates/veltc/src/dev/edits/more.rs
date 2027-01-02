//! Functions, constants and types that a file has more than before, wherever they are written: a warm reload checks
//! them as edited ones, in the check that is kept without them (docs/internals/design/dev-warm-front-end.md "A
//! definition more").

use std::path::PathBuf;
use std::sync::Arc;

use crate::driver::MORE;

use super::{users::words, Def, File, Snapshot};

/// The definitions of `a`, each with the same one of `b`, and those `b` has besides, where a reload can add all
/// of these. `None` where something else differs in which definitions there are, or in the code
/// between them.
pub(super) fn paired<'f>(a: &'f File, b: &'f File) -> Option<(Pairs<'f>, Vec<&'f Def>)> {
    let may_add = a.script.is_empty() && b.script.is_empty();
    let (mut pairs, mut more) = (vec![], vec![]);
    let mut left = a.defs.iter().peekable();
    // The code around them, that around one more joined.
    let mut around = b.rest.split('\u{0}');
    let mut rest = around.next().unwrap_or_default().to_string();
    for d in &b.defs {
        // (As many are in the same order: what differs in one is told by who compares them.)
        let same = |was: &&Def| a.defs.len() == b.defs.len() || was.name == d.name;
        match left.next_if(same) {
            Some(was) => {
                pairs.push((was, d));
                rest.push('\u{0}');
            }
            None if may_add && d.may_be_added() => more.push(d),
            None => return None,
        }
        rest.push_str(around.next().unwrap_or_default());
    }
    // (A file whose whole text is compared has no definitions, and what is left here is that of it.)
    around.for_each(|part| {
        rest.push('\u{0}');
        rest.push_str(part);
    });
    (left.next().is_none() && rest == a.rest).then_some((pairs, more))
}

type Pairs<'f> = Vec<(&'f Def, &'f Def)>;

/// Why one of the definitions more in `found` ([`MORE`]) needs a cold check: its file in `base`, the version whose
/// check is kept, has its name already.
pub(super) fn has_no_name_used(base: &Snapshot, found: &[(PathBuf, String)]) -> Result<(), String> {
    for (path, name) in found {
        let Some(name) = name.strip_prefix(MORE) else {
            continue;
        };
        let name = name.rsplit(' ').next().unwrap_or(name);
        if base.files.get(path).is_some_and(|f| f.names(name)) {
            return Err(format!(
                "{}: the new `{name}` has a name used there",
                path.display()
            ));
        }
    }
    Ok(())
}

impl Def {
    fn may_be_added(&self) -> bool {
        let start = self.shape.trim_start_matches("export ");
        let function = start.trim_start_matches("async ").starts_with("function ")
            && self.bodies.len() == 1
            && self.name != "main";
        // (All of its value is a body, and not some functions in it: nothing of it is decided elsewhere.)
        let constant = start.starts_with("const ")
            && self.name.starts_with("const ")
            && self.bodies.len() == 1
            && self.shape.trim_end_matches(';').ends_with("{…}");
        let ty = start.starts_with("interface ") || start.starts_with("type ");
        // (No decorated parameter.)
        (function || constant || ty) && !self.shape.contains('@')
    }
}

impl File {
    /// Is `name` a word of its own in this file's code, not a member's name? Code that means something else
    /// by it (a global of the language, a tag, what it exports) would mean a definition of that name.
    fn names(&self, name: &str) -> bool {
        let has = |text: &str| {
            words(text).any(|(at, w)| {
                w == name && (!text[..at].ends_with('.') || text[..at].ends_with("..."))
            })
        };
        let of = |d: &Def| has(&d.shape) || d.bodies.iter().any(|b| has(&b.text));
        has(&self.rest) || self.defs.iter().any(of)
    }
}

impl Snapshot {
    /// This version without the definitions its files have more than those of `base` ([`paired`]), and
    /// their names, each with its file: a check that starts from `base` made them itself, and the next save may
    /// have others in their place, or none.
    pub(super) fn without_more(&self, base: &Snapshot) -> (Snapshot, Vec<(PathBuf, String)>) {
        let (mut out, mut gone) = (self.clone(), vec![]);
        for (path, file) in &mut out.files {
            let Some(was) = base.files.get(path).filter(|f| !Arc::ptr_eq(f, file)) else {
                continue;
            };
            let Some((_, more)) = paired(was, file).filter(|p| !p.1.is_empty()) else {
                continue;
            };
            let names: Vec<String> = more.iter().map(|d| d.name.clone()).collect();
            let file = Arc::make_mut(file);
            file.defs.retain(|d| !names.contains(&d.name));
            file.rest.clone_from(&was.rest);
            gone.extend(names.iter().map(|n| (path.clone(), format!("{MORE}{n}"))));
        }
        gone.sort();
        (out, gone)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::super::{located_since, Snapshot};
    use crate::driver::PLACES;

    const V1: &str = "import { helper } from \"./util\";
class User {
  greet(): string { return helper(); }
}
const [a, b] = [1, 2];
function twice(n: number): number {
  return n * 2;
}
";

    #[test]
    fn functions_more_are_told_apart_from_other_definitions() {
        let of = |text: &str| Snapshot::of([(Path::new("main.velt"), text)]);
        let since = |last: Option<&str>, now: &str| {
            let last = last.map(of);
            located_since(&of(V1), last.as_ref(), &of(now)).map(|found| {
                (found.into_iter().map(|(_, n)| n))
                    .filter(|n| n != PLACES)
                    .collect::<Vec<_>>()
            })
        };
        let names = |of: &[&str]| Ok(of.iter().map(|n| n.to_string()).collect::<Vec<_>>());
        let (f, g) = (
            "function f(n: number) { return n; }\n",
            "export async function g() {}\n",
        );
        let other = "function f(n: number, m = 1) { return n + m; }\n";
        for place in ["class User", "const [a", "function twice", ""] {
            let with = |more: &str| match place {
                "" => format!("{V1}{more}"),
                _ => V1.replacen(place, &format!("{more}{place}"), 1),
            };
            assert_eq!(since(None, &with(f)), names(&["+f"]), "{place}");
            let component =
                "interface Props { n: number }\nconst Count = made<Props>((p) => () => p.n);\n";
            assert_eq!(
                since(None, &with(component)),
                names(&["+type Props", "+const Count"])
            );
            let typed = with(&component.replace("n: number", "n: string"));
            assert_eq!(
                since(Some(&with(component)), &typed),
                names(&["+type Props", "+const Count"])
            );
            let two = with(&format!("{f}// It.\n{g}"));
            assert_eq!(since(None, &two), names(&["+f", "+g"]));
            // Its body and its signature are its own while the kept check is without it, and it may go.
            assert_eq!(since(Some(&with(f)), &with(other)), names(&["+f"]));
            assert_eq!(since(Some(&with(f)), &with(g)), names(&["+g", "+f"]));
            assert_eq!(since(Some(&with(f)), V1), names(&["+f"]));
            assert_eq!(since(Some(&two), &with(g)), names(&["+g", "+f"]));
            // Beside the edit of another.
            let used = with(f).replace("n * 2", "f(n)");
            assert_eq!(since(None, &used), names(&["twice", "+f"]));
            assert_eq!(since(Some(&used), &with(f)), names(&["+f", "twice"]));
            for cold in [
                "function main() {}\n",
                "export default function f() {}\n",
                "class F {}\n",
                "let f = 1;\n",
                "const [f] = [1];\n",
                "const f = twice(1), g = 2;\n",
                "interface User { n: number }\n",
                "const helper = twice(1);\n",
                "function* f() {}\n",
                "console.log(1);\n",
                "x y;\n",
                // Names the file has: a type, an import, a parameter.
                "function User() {}\n",
                "function helper() {}\n",
                "function n() {}\n",
            ] {
                assert!(since(None, &with(cold)).is_err(), "{cold} at {place}");
            }
        }
        // One that is gone, or in another's place.
        assert!(since(None, &V1.replace("function twice", "function thrice")).is_err());
        assert!(since(
            None,
            &format!("{f}{}", V1.replacen("class User", "class Usher", 1))
        )
        .is_err());
    }
}
