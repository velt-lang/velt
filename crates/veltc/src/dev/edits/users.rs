//! The bodies that may hold a copy of a constant's value, for a save that changes it.
//!
//! `const GAP = 18` is no place in memory: the check writes the `18` where the constant is read, or
//! reads it there for what it decides (`case GAP:`, `` `${BASE}/users` ``), and so does lowering. So
//! a body that names an edited constant is checked and lowered again with it, and so are those that
//! name a constant computed of it (`const WIDE = GAP * 2`). One made by a function of its own
//! (an object, a call: `Body::copied` is false) is asked for its value, whoever names it.
//!
//! What counts is not the new text alone: with `K = 5` made `K = next(1)`, the kept check and the
//! running version hold the 5. So a constant is one that is copied if it was in any version the
//! save starts from.
//!
//! By name, in the text: a body that has a variable of its own of that name is checked again
//! for nothing, but none is missed. Where a constant is named outside a body (a type, a
//! decorator, a parameter's default, the root file's statements), what it decides there isn't
//! made again: such a save is checked cold.

use super::{File, Snapshot};
use std::collections::HashSet;
use std::path::PathBuf;

/// With more bodies than this to check again a cold check is not much slower.
const MOST: usize = 400;

/// `found` with the bodies of `new`'s files that may hold a copy of the value of one of its
/// constants (module docs); why the save must be checked cold. `before`: the versions the save
/// starts from (the kept check's and the running one).
pub(super) fn with_users(
    before: &[&Snapshot],
    new: &Snapshot,
    mut found: Vec<(PathBuf, String)>,
) -> Result<Vec<(PathBuf, String)>, String> {
    let mut todo: Vec<(PathBuf, String)> = found.clone();
    let mut seen: HashSet<(PathBuf, String)> = todo.iter().cloned().collect();
    while let Some((path, body)) = todo.pop() {
        let Some(name) = body.strip_prefix("const ") else {
            continue;
        };
        let mut versions = before.iter().copied().chain([new]);
        if !versions.any(|v| v.copies(&path, &body)) {
            continue;
        }
        for user in users(new, &path, name)? {
            if seen.insert(user.clone()) {
                found.push(user.clone());
                todo.push(user);
            }
        }
        if found.len() > MOST {
            return Err(format!("more than {MOST} functions may use `{name}`"));
        }
    }
    Ok(found)
}

impl Snapshot {
    /// Is the value of the constant with this body copied to where it is read, in this version?
    fn copies(&self, path: &PathBuf, body: &str) -> bool {
        (self.files.get(path).into_iter())
            .flat_map(|f| f.defs.iter().flat_map(|d| &d.bodies))
            .any(|b| b.name == body && b.copied)
    }
}

/// The bodies that name the constant `name` (`GAP`, `Theme.gap`) of the file `own`.
fn users(new: &Snapshot, own: &PathBuf, name: &str) -> Result<Vec<(PathBuf, String)>, String> {
    let (member, last) = match name.rsplit_once('.') {
        Some((_, last)) => (true, last),
        None => (false, name),
    };
    // The texts a JSX runtime puts between expressions, read by their names alone
    // (velt_sema `jsx/provider.rs`).
    if last.starts_with("jsx") {
        return Err(format!("`{name}` may be read by the code made of JSX"));
    }
    let names = aliases(new, last);
    if names.contains("default") {
        return Err(format!("`{name}` is its module's default export"));
    }
    let mut out = vec![];
    for (path, file) in &new.files {
        // A name reaches another file through an import of it, or as a property.
        let through = member || path == own || file.imports_any(&names);
        let property = member || file.may_have_modules();
        if !through && !property {
            continue;
        }
        let named = |text: &str| {
            words(text).any(|(at, w)| {
                names.contains(w)
                    && if is_property(text, at) {
                        property
                    } else {
                        through || property
                    }
            })
        };
        if file.script.iter().any(|s| named(s)) {
            return Err(format!("the program's top-level statements name `{name}`"));
        }
        for def in &file.defs {
            let itself = path == own && def.name == format!("const {name}");
            let declares = path == own && member && name.starts_with(&format!("{}.", def.name));
            // Its own declaration names it once.
            let once = usize::from(itself || declares);
            let outside = words(&def.shape)
                .filter(|(at, w)| names.contains(*w) && (property || !is_property(&def.shape, *at)))
                .count();
            if !def.import && outside > once {
                return Err(format!("`{}` names `{name}` outside a body", def.name));
            }
            for body in def.bodies.iter().filter(|b| named(&b.text)) {
                out.push((path.clone(), body.name.clone()));
            }
        }
    }
    Ok(out)
}

/// `name` and what the program's imports and exports call it besides (`GAP as Space`).
fn aliases(new: &Snapshot, name: &str) -> HashSet<String> {
    let mut names = HashSet::from([name.to_string()]);
    loop {
        let before = names.len();
        for def in new
            .files
            .values()
            .flat_map(|f| &f.defs)
            .filter(|d| d.import)
        {
            let words: Vec<&str> = words(&def.shape).map(|(_, w)| w).collect();
            for w in words.windows(3) {
                if w[1] == "as" && names.contains(w[0]) {
                    names.insert(w[2].to_string());
                }
            }
        }
        if names.len() == before {
            return names;
        }
    }
}

impl File {
    /// Does it import or export one of `names`?
    fn imports_any(&self, names: &HashSet<String>) -> bool {
        (self.defs.iter().filter(|d| d.import))
            .any(|d| words(&d.shape).any(|(_, w)| names.contains(w)))
    }

    /// May it reach a constant as a property: of a module (`import * as ns`, `await import(…)`) or
    /// of the global object?
    fn may_have_modules(&self) -> bool {
        let star = |d: &super::Def| d.import && d.shape.contains('*');
        self.defs.iter().any(star)
            || self.src.contains("import(")
            || self.src.contains("globalThis")
    }
}

/// Is the word at `at` of `text` a property's name (`a.b`, `a?.b`)?
fn is_property(text: &str, at: usize) -> bool {
    let before = text[..at].trim_end();
    before.ends_with('.') && !before.ends_with("...")
}

/// The identifiers of `text`, comments and strings included, with where they start.
fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let part = |c: char| c == '_' || c == '$' || c.is_alphanumeric();
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at + text[at..].find(part)?;
        let end = text[start..]
            .find(|c| !part(c))
            .map_or(text.len(), |n| start + n);
        at = end;
        Some((start, &text[start..end]))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn users_of(files: &[(&str, &str)], edited: (&str, &str)) -> Result<Vec<String>, String> {
        let new = Snapshot::of(files.iter().map(|(p, t)| (Path::new(*p), *t)));
        let found = with_users(&[], &new, vec![(edited.0.into(), edited.1.into())])?;
        let mut out: Vec<String> = (found.iter().skip(1))
            .map(|(p, n)| format!("{}: {n}", p.display()))
            .collect();
        out.sort();
        Ok(out)
    }

    const LIB: &str = "export const GAP = 18;
export const WIDE = GAP * 2;
export const CARD = { gap: WIDE };
export class Theme { static readonly pad = GAP; draw() { return Theme.pad; } }
export function near(): number { return GAP; }
export function far(): number { return CARD.gap; }
";

    #[test]
    fn those_that_name_it_or_a_constant_computed_of_it() {
        let main = "import { WIDE as W, near } from \"./lib\";
function a(): number { return W; }
function b(o: { GAP: number }): number { return o.GAP + near(); }
function main() { console.log(a()); }
";
        let ns = "import * as lib from \"./lib\";
export function c(): number { return lib.GAP; }
export const d = () => lib.CARD.gap;
";
        let files = [("lib.velt", LIB), ("main.velt", main), ("ns.velt", ns)];
        assert_eq!(
            users_of(&files, ("lib.velt", "const GAP")).unwrap(),
            [
                "lib.velt: Theme.draw",
                "lib.velt: const CARD",
                "lib.velt: const Theme.pad",
                "lib.velt: const WIDE",
                "lib.velt: near",
                "main.velt: a",
                "ns.velt: c",
            ]
        );
        // One that is made is asked for.
        assert!(users_of(&files, ("lib.velt", "const CARD"))
            .unwrap()
            .is_empty());
        assert!(users_of(&files, ("lib.velt", "near")).unwrap().is_empty());
    }

    #[test]
    fn what_a_version_before_copied_is_asked_for_too() {
        let of = |k: &str| {
            let src =
                format!("const K = {k};\nconst WIDE = K * 2;\nfunction f() {{ return WIDE; }}");
            Snapshot::of([(Path::new("main.velt"), &*src)])
        };
        let users = |before: &[&Snapshot], new: &Snapshot| {
            let edited = vec![("main.velt".into(), "const K".to_string())];
            with_users(before, new, edited).unwrap().len() - 1
        };
        let (copied, made) = (of("5"), of("next(1)"));
        assert_eq!(users(&[&copied, &made], &made), 2);
        assert_eq!(users(&[&made, &copied], &made), 2);
        assert_eq!(users(&[&made, &made], &copied), 2);
        assert_eq!(users(&[&made, &made], &made), 0);
    }

    #[test]
    fn one_named_outside_a_body_is_checked_cold() {
        for (rest, why) in [
            (
                "function f(n = GAP): void {}",
                "`f` names `GAP` outside a body",
            ),
            ("type G = typeof GAP;", "names `GAP` outside a body"),
            (
                "@align(GAP) class C { n: i32 = 0; }",
                "`C` names `GAP` outside a body",
            ),
            (
                "class C { n: number = GAP; }",
                "`C` names `GAP` outside a body",
            ),
            ("console.log(GAP);", "top-level statements name `GAP`"),
            ("export { GAP as default };", "default export"),
        ] {
            let src = format!("const GAP = 18;\nfunction g() {{ return GAP; }}\n{rest}\n");
            let said = users_of(&[("main.velt", &src)], ("main.velt", "const GAP"));
            assert!(
                said.as_ref().is_err_and(|s| s.contains(why)),
                "{rest}: {said:?}"
            );
        }
    }
}
