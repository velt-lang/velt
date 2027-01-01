//! Functions, constants and types that a file has more than before, wherever they are written: a warm reload checks
//! them as edited ones, in the check that is kept without them (docs/internals/design/dev-warm-front-end.md "A
//! definition more").

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use crate::driver::{GONE, MORE};

use super::{users::words, Def, File, Snapshot};

/// How the definitions of a file `a` are those of `b`, another version of it.
#[derive(Default)]
pub(super) struct Paired<'f> {
    /// Those both have.
    pub both: Vec<(&'f Def, &'f Def)>,
    /// Those `b` alone has, and `a` alone: all of them such as a reload can add or leave out.
    pub more: Vec<&'f Def>,
    pub gone: Vec<&'f Def>,
}

/// `None` where something else differs in which definitions there are, or in the code between them.
pub(super) fn paired<'f>(a: &'f File, b: &'f File) -> Option<Paired<'f>> {
    let in_order = || a.defs.len() == b.defs.len() && a.rest == b.rest;
    by_name(a, b).or_else(|| {
        // (As many in the same order: what differs in one is told by who compares them.)
        in_order().then(|| Paired {
            both: a.defs.iter().zip(&b.defs).collect(),
            ..Paired::default()
        })
    })
}

fn by_name<'f>(a: &'f File, b: &'f File) -> Option<Paired<'f>> {
    let may = a.script.is_empty() && b.script.is_empty();
    let mut out = Paired::default();
    let names: HashSet<&str> = b.defs.iter().map(|d| &*d.name).collect();
    let gone = |d: &&Def| !names.contains(&*d.name);
    let mut left = a.defs.iter().peekable();
    for d in &b.defs {
        out.gone.extend(std::iter::from_fn(|| left.next_if(gone)));
        match left.next_if(|was| was.name == d.name) {
            Some(was) => out.both.push((was, d)),
            None => out.more.push(d),
        }
    }
    out.gone.extend(left);
    let mut one_sided = out.more.iter().chain(&out.gone);
    let told = one_sided.all(|d| may && d.may_be_added());
    let alike = a.rest_without(&out.gone) == b.rest_without(&out.more);
    (told && alike).then_some(out)
}

/// Why one of the definitions more or fewer in `found` ([`MORE`], [`GONE`]) needs a cold check: its file in `base`,
/// the version whose check is kept, has its name already, or code of `new` still names it.
pub(super) fn has_no_name_used(
    (base, new): (&Snapshot, &Snapshot),
    found: &[(PathBuf, String)],
) -> Result<(), String> {
    for (path, name) in found {
        if let Some(gone) = name.strip_prefix(GONE) {
            // (What a file keeps to itself no other can name: one that lists it among its exports names it there.)
            let was = base
                .files
                .get(path)
                .and_then(|f| f.defs.iter().find(|d| d.name == gone));
            let exported = was.is_none_or(|d| d.shape.starts_with("export "));
            let name = gone.rsplit(' ').next().unwrap_or(gone);
            let elsewhere = |(p, f): (&PathBuf, &Arc<File>)| match p == path {
                true => f.names(name),
                false => exported && f.may_import(name),
            };
            if new.files.iter().any(elsewhere) {
                return Err(format!("`{name}` is gone, and still named"));
            }
        }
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
    /// The code around its definitions, that around each of `out`, some of them, joined.
    fn rest_without(&self, out: &[&Def]) -> String {
        let mut around = self.rest.split('\u{0}');
        let mut rest = around.next().unwrap_or_default().to_string();
        let mut defs = self.defs.iter();
        for part in around {
            if !defs
                .next()
                .is_some_and(|d| out.iter().any(|o| std::ptr::eq(*o, d)))
            {
                rest.push('\u{0}');
            }
            rest.push_str(part);
        }
        rest
    }

    /// May this file, another than that of an export `name`, import it, or have all of a module?
    fn may_import(&self, name: &str) -> bool {
        let import = |d: &Def| {
            d.import && (d.shape.contains('*') || words(&d.shape).any(|(_, w)| w == name))
        };
        self.defs.iter().any(import) || self.src.contains("import(")
    }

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
            let Some(found) = paired(was, file).filter(|p| !p.more.is_empty()) else {
                continue;
            };
            let names: Vec<String> = found.more.iter().map(|d| d.name.clone()).collect();
            let rest = file.rest_without(&found.more);
            let file = Arc::make_mut(file);
            file.defs.retain(|d| !names.contains(&d.name));
            file.rest = rest;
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
        // One that is gone, where nothing names it, and another in its place.
        assert_eq!(
            since(None, &V1.replace("function twice", "function thrice")),
            names(&["-twice", "+thrice"])
        );
        let without = V1
            .split("function twice")
            .next()
            .expect("the text before it");
        assert_eq!(since(None, without), names(&["-twice"]));
        // There again, of the kept check's: as one that is edited.
        assert_eq!(since(Some(without), V1), names(&["twice"]));
        assert_eq!(
            since(Some(without), &V1.replace("n * 2", "n * 3")),
            names(&["twice"])
        );
        assert!(since(None, &format!("{without}const four = twice(2);\n")).is_err());
        assert!(since(
            None,
            &format!("{f}{}", V1.replacen("class User", "class Usher", 1))
        )
        .is_err());
    }
}
