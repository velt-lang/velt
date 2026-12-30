//! What definitions and types are called on disk (`velt_sema::interface::DiskNames`): the same in each program
//! and checkout that has the same source, and never one name for two things a program has.

mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;

use common::programs::load_file;
use velt_sema::hir::{self, Def, DefId, TyId};
use velt_sema::interface::{DiskNames, Place, Root};

/// A checkout: packages in directories of their names, `lib-1.0.0` a fetched one.
struct Checkout(tempfile::TempDir);

struct Checked {
    program: hir::Program,
    places: BTreeMap<String, Place>,
}

impl Checkout {
    fn new(files: &[(&str, &str)]) -> Checkout {
        let checkout = Checkout(tempfile::tempdir().unwrap());
        for (file, text) in files {
            let path = checkout.path(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        checkout
    }

    fn path(&self, file: &str) -> PathBuf {
        self.0.path().join(file)
    }

    /// The program that begins with `file`.
    fn check(&self, file: &str) -> Checked {
        let loaded = load_file(&self.path(file));
        let (program, said) = loaded.check();
        assert!(
            said.iter().all(|d| !d.is_error()),
            "{}",
            loaded.render(&said)
        );
        let here = self.0.path().to_string_lossy().replace('\\', "/");
        let place = |module: &str| {
            if let Some(path) = module.strip_prefix("std/") {
                let path = format!("{path}.velt");
                return Some(Place {
                    root: Root::Std,
                    path,
                });
            }
            // They go from the program's first file, those beside its directory from the checkout.
            let whole = match module.strip_prefix(&here) {
                Some(path) => format!("{path}.velt"),
                None if module.is_empty() => file.to_string(),
                None => format!("{}/{module}.velt", file.rsplit_once('/')?.0),
            };
            let (package, path) = whole.trim_start_matches('/').split_once('/')?;
            let root = match package.split_once('-') {
                Some((package, version)) => Root::Fetched {
                    package: package.into(),
                    version: version.into(),
                },
                None => Root::Own {
                    package: package.into(),
                },
            };
            let path = path.into();
            Some(Place { root, path })
        };
        let places = (loaded.modules.iter().enumerate()).filter_map(|(i, m)| {
            let name = if i == loaded.root { "" } else { &m.path };
            Some((name.to_string(), place(name)?))
        });
        Checked {
            places: places.collect(),
            program: program.unwrap(),
        }
    }
}

impl Checked {
    /// Has the program call the function `name` otherwise.
    fn rename(&mut self, name: &str, other: &str) {
        let mut fns = self.program.defs.present_mut();
        let found = fns.find_map(|(_, def)| match def {
            Def::Fn(f) if f.name == name => Some(f),
            _ => None,
        });
        found.unwrap().name = other.to_string();
    }

    fn with<T>(&self, f: impl FnOnce(&mut DiskNames, &hir::Program) -> T) -> T {
        let place = |module: &str| self.places.get(module).cloned();
        f(&mut DiskNames::new(&self.program, &place), &self.program)
    }

    /// The name on disk of each definition that isn't std's, by what the program calls it.
    fn names(&self) -> Vec<(String, Option<String>)> {
        self.with(|names, p| {
            let all = (0..p.defs.len() as u32).map(DefId);
            let of = |d: DefId| {
                let name = called(p.def(d))?;
                (!name.starts_with("std/"))
                    .then(|| (name.to_string(), names.definition(d).map(|n| n.text)))
            };
            all.filter_map(of).collect()
        })
    }

    /// Of the definition the program calls `name`, whichever module it is in, the only one.
    fn name(&self, name: &str) -> Option<String> {
        let is = |n: &str| {
            n == name || n.ends_with(&format!("::{name}")) || n.ends_with(&format!("/{name}"))
        };
        let mut all = self.names().into_iter().filter(|(n, _)| is(n));
        let (_, found) = all.next().unwrap_or_else(|| panic!("no {name}"));
        assert_eq!(all.next(), None, "{name} twice");
        found
    }

    /// The name of the result's type of function `name`.
    fn result(&self, name: &str) -> Option<[u8; 32]> {
        self.with(|names, p| {
            let ret = p.defs.iter().find_map(|d| match d {
                Def::Fn(f) if f.name == name || f.name.ends_with(&format!("/{name}")) => {
                    Some(f.ret)
                }
                _ => None,
            });
            names.ty(ret.unwrap()).map(|n| n.hash)
        })
    }
}

fn called(def: &Def) -> Option<&str> {
    Some(match def {
        Def::Fn(f) => &f.name,
        Def::Adt(a) => &a.name,
        Def::Enum(e) => &e.name,
        Def::Interface(i) => &i.name,
        Def::Global(g) => &g.name,
        Def::ExternFn(_) | Def::Absent => return None,
    })
}

const LIB: &str = "export class User { name = \"u\"; }
export function each(xs: i64[]): i64[] { return xs.map((x) => x + 1).filter((x) => x > 1); }
export function user(): User { return new User(); }
export function either(n: i64): User | string { return n > 0 ? new User() : \"none\"; }
";

const MAIN: &str = "import { each, user, either } from \"./lib\";
console.log(each([1, 2]).length, user().name, either(1) == \"none\");
";

#[test]
fn a_source_in_two_checkouts_has_the_same_names() {
    let files = [("app/src/main.velt", MAIN), ("app/src/lib.velt", LIB)];
    let (first, second) = (Checkout::new(&files), Checkout::new(&files));
    let names = first.check("app/src/main.velt").names();
    assert_eq!(names, second.check("app/src/main.velt").names());
    assert!(names.iter().all(|(_, name)| name.is_some()), "{names:?}");
    let place = first.0.path().to_string_lossy().into_owned();
    let unplaced = |(_, name): &(_, Option<String>)| !name.as_ref().unwrap().contains(&place);
    assert!(names.iter().all(unplaced), "{names:?}");
}

/// A module is called by its place in its package, not by the way from the program's first file.
#[test]
fn a_module_has_the_same_names_in_another_program() {
    let test = MAIN.replace("./lib", "../src/lib");
    // A program of its own as well.
    let lib = format!("{LIB}console.log(each([1]).length);\n");
    let checkout = Checkout::new(&[
        ("app/src/main.velt", MAIN),
        ("app/src/lib.velt", &lib),
        ("app/tests/a.velt", &test),
    ]);
    let (main, test) = (
        checkout.check("app/src/main.velt"),
        checkout.check("app/tests/a.velt"),
    );
    let expected = Some("fn own:app:src/lib.velt::each".to_string());
    assert_eq!(main.name("lib::each"), expected);
    assert_eq!(test.name("lib::each"), expected);
    let own = checkout.check("app/src/lib.velt");
    assert_eq!(own.name("each"), expected);
    assert_eq!(main.result("lib::either"), test.result("lib::either"));
    assert_eq!(main.result("lib::either"), own.result("either"));
}

#[test]
fn closures_are_told_apart_by_their_place_in_the_function() {
    let closure = |lib: &str, n: usize| {
        let checkout = Checkout::new(&[("app/src/main.velt", MAIN), ("app/src/lib.velt", lib)]);
        checkout
            .check("app/src/main.velt")
            .name(&format!("lib::each::{{closure#{n}}}"))
    };
    let of = |n: usize| Some(format!("fn own:app:src/lib.velt::each::{{closure#{n}}}"));
    assert_eq!((closure(LIB, 0), closure(LIB, 1)), (of(0), of(1)));
    // One before the others moves their names: each finds what was kept of another's text, which the reader
    // sees by what it is made of.
    let more = LIB.replace(
        "xs.map((x) => x + 1)",
        "xs.map((x) => x * 3).map((x) => x + 1)",
    );
    assert_eq!(
        (closure(&more, 0), closure(&more, 1), closure(&more, 2)),
        (of(0), of(1), of(2))
    );
}

/// `velt dev` numbers closures otherwise after an edit (`closure_names.rs`): the place is what counts.
#[test]
fn a_closure_s_number_in_the_program_is_no_part_of_its_name() {
    let checkout = Checkout::new(&[("app/src/main.velt", MAIN), ("app/src/lib.velt", LIB)]);
    let mut checked = checkout.check("app/src/main.velt");
    let (first, second) = ("lib::each::{closure#0}", "lib::each::{closure#1}");
    let before = (checked.name(first), checked.name(second));
    checked.rename(first, "lib::each::{closure#7}");
    assert_eq!(
        (checked.name("lib::each::{closure#7}"), checked.name(second)),
        before
    );
}

/// Two packages with the same path below their roots, a fetched one of two versions, and a directory called as
/// a package.
#[test]
fn packages_are_told_apart() {
    let main = "import { user as a } from \"../../one/src/lib\";
import { user as b } from \"../../two/src/lib\";
import { user as c } from \"../../lib-1.0.0/src/lib\";
import { user as d } from \"../../lib-1.1.0/src/lib\";
import { user as e } from \"./one/src/lib\";
console.log(a().name, b().name, c().name, d().name, e().name);
";
    let checkout = Checkout::new(&[
        ("app/src/main.velt", main),
        ("one/src/lib.velt", LIB),
        ("two/src/lib.velt", LIB),
        ("lib-1.0.0/src/lib.velt", LIB),
        ("lib-1.1.0/src/lib.velt", LIB),
        ("app/src/one/src/lib.velt", LIB),
    ]);
    let names = checkout.check("app/src/main.velt").names();
    let mut users: Vec<String> = (names.into_iter())
        .filter(|(n, _)| n.ends_with("::User"))
        .map(|(_, name)| name.unwrap())
        .collect();
    users.sort();
    let expected = [
        "type fetched:lib@1.0.0:src/lib.velt::User",
        "type fetched:lib@1.1.0:src/lib.velt::User",
        "type own:app:src/one/src/lib.velt::User",
        "type own:one:src/lib.velt::User",
        "type own:two:src/lib.velt::User",
    ];
    assert_eq!(users, expected);
}

/// The text of `User | string` says nothing of which `User`.
#[test]
fn types_that_read_alike_are_told_apart() {
    let either = |main: &str| {
        let checkout = Checkout::new(&[
            ("app/src/main.velt", main),
            ("app/src/one.velt", LIB),
            ("app/src/two.velt", LIB),
        ]);
        let checked = checkout.check("app/src/main.velt");
        let result = |name: &str| {
            checked
                .with(|_, p| has(p, name))
                .then(|| checked.result(name).unwrap())
        };
        (result("one::either"), result("two::either"))
    };
    let (one, two) = ("from \"./one\";\n", "from \"./two\";\n");
    let of_one = either(&format!(
        "import {{ either }} {one}console.log(either(1) == \"\");\n"
    ))
    .0;
    let of_two = either(&format!(
        "import {{ either }} {two}console.log(either(1) == \"\");\n"
    ))
    .1;
    assert!(of_one.is_some() && of_one != of_two);
    let both = format!(
        "import {{ either as a }} {one}import {{ either as b }} {two}console.log(a(1) == \"\", b(1) == \"\");\n"
    );
    assert_eq!(either(&both), (of_one, of_two));
}

fn has(p: &hir::Program, name: &str) -> bool {
    p.defs.iter().any(|d| called(d) == Some(name))
}

/// Object types that have each other in them, asked for in any order.
#[test]
fn a_type_that_has_itself_in_it_has_a_name() {
    let source = |more: &str| {
        format!(
            "function tree(n: i64): {{ kids: Tree[], up: Tree | null{more} }} {{ throw new Error(`${{n}}`); }}
type Tree = {{ kids: Tree[], up: Tree | null{more} }};
function first(): Tree {{ return tree(1); }}
function many(): Tree[] {{ return [tree(2)]; }}
console.log(first().kids.length, many().length);
"
        )
    };
    let check = |more: &str| {
        let checkout = Checkout::new(&[("app/src/main.velt", &source(more))]);
        checkout.check("app/src/main.velt")
    };
    let checked = check("");
    let tys = |checked: &Checked, backwards: bool| -> Vec<Option<String>> {
        checked.with(|names, p| {
            let mut all: Vec<TyId> = (p.defs.iter())
                .filter_map(|d| match d {
                    Def::Fn(f) if ["tree", "first", "many"].contains(&f.name.as_str()) => {
                        Some(f.ret)
                    }
                    _ => None,
                })
                .collect();
            if backwards {
                all.reverse();
            }
            let mut found: Vec<_> = all.iter().map(|t| names.ty(*t).map(|n| n.text)).collect();
            if backwards {
                found.reverse();
            }
            found
        })
    };
    let names = tys(&checked, false);
    assert!(names.iter().all(Option::is_some), "{names:?}");
    assert_eq!(names, tys(&checked, true));
    assert_ne!(names, tys(&check(", size: i64"), false));
}

/// Two that read alike, with a class of another module in each.
#[test]
fn types_with_themselves_in_them_are_told_apart() {
    let many = |module: &str| {
        let main = format!(
            "import {{ User }} from \"./{module}\";
type Tree = {{ kids: Tree[], of: User }};
function many(): Tree[] {{ const of = new User(); return [{{ kids: [], of }}]; }}
console.log(many().length);
"
        );
        let files = [
            ("app/src/main.velt", main.as_str()),
            ("app/src/one.velt", LIB),
            ("app/src/two.velt", LIB),
        ];
        Checkout::new(&files)
            .check("app/src/main.velt")
            .result("many")
    };
    let (one, two) = (many("one"), many("two"));
    assert!(one.is_some() && two.is_some());
    assert_ne!(one, two);
    assert_eq!(one, many("one"));
}

/// What a generator made is numbered by the program: another one's `1` is of another type.
#[test]
fn generated_code_has_no_name() {
    let checkout = Checkout::new(&[("app/src/main.velt", MAIN), ("app/src/lib.velt", LIB)]);
    let mut checked = checkout.check("app/src/main.velt");
    let write = "<generated>/std/encoding/json/generated/1::write";
    checked.rename("lib::user", write);
    assert_eq!(checked.name(write), None);
}

/// Two definitions that nothing tells apart have none, nor has what is named after them.
#[test]
fn what_is_not_told_apart_has_no_name() {
    let checkout = Checkout::new(&[("app/src/main.velt", MAIN), ("app/src/lib.velt", LIB)]);
    let mut checked = checkout.check("app/src/main.velt");
    let mut users = checked
        .program
        .defs
        .iter()
        .filter(|d| called(d) == Some("lib::User"));
    let again = users.next().unwrap().clone();
    checked.program.defs.push(again);
    let names = checked.names();
    let users: Vec<_> = names.iter().filter(|(n, _)| n == "lib::User").collect();
    assert_eq!(users.len(), 2);
    assert!(users.iter().all(|(_, name)| name.is_none()), "{users:?}");
    assert_eq!(
        checked.result("lib::either"),
        None,
        "a union with one in it"
    );
    assert!(checked.name("lib::each").is_some());
}
