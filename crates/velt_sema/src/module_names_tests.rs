//! A module has the name the loader gave it, unless two files have it.

use velt_common::{FileId, Span};

use super::ModuleNames;
use crate::hir::{Def, Program};
use crate::script_locals::sema_tests::programs;

const SRC: &str = "class Point { x = 1; }\nconst p = new Point();\nconsole.log(p.x);\n";

fn point(p: &Program) -> (usize, FileId) {
    let at = (p.defs.iter()).position(|d| matches!(d, Def::Adt(a) if a.name == "Point"));
    let at = at.expect("the class");
    let Def::Adt(a) = &p.defs[at] else {
        unreachable!()
    };
    (at, a.span.file)
}

#[test]
fn a_file_is_called_by_its_module() {
    let p = programs::ok_src(SRC);
    let names = ModuleNames::of(&p, |_| false);
    let (at, file) = point(&p);
    // The root file, whose definitions' names say no module.
    assert_eq!(names.name(file), Some("main"));
    assert!(names.tells(&p.defs[at]));
    assert!(p.defs.iter().any(|d| match d {
        Def::Adt(a) => names.name(a.span.file) == a.name.split_once("::").map(|(m, _)| m),
        _ => false,
    }));
}

#[test]
fn two_files_of_one_name_have_none() {
    let mut p = programs::ok_src(SRC);
    let (at, file) = point(&p);
    let class = |file: FileId| {
        let mut other = p.defs[at].clone();
        if let Def::Adt(a) = &mut other {
            (a.name, a.span) = ("json/parse::Point".into(), Span::new(file, 1, 2));
        }
        other
    };
    let there = [FileId(file.0 + 1000), FileId(file.0 + 1001)];
    let both = there.map(class);
    p.defs.push(both[0].clone());
    let names = ModuleNames::of(&p, |_| false);
    assert_eq!(names.name(there[0]), Some("json/parse"));
    assert!(names.tells(&both[0]));
    p.defs.push(both[1].clone());
    let names = ModuleNames::of(&p, |_| false);
    assert_eq!(there.map(|f| names.name(f)), [None, None]);
    assert!(!names.tells(&both[0]) && !names.tells(&both[1]));
    assert!(names.tells(&p.defs[at]), "another file's keep theirs");
}
