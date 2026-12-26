//! Each part of a function's key ([`super::key`]) is there for a reason: here are, for each, two
//! programs whose function has the same parts but this one, and is compiled to something else.

use velt_vir::vir::{
    Const, Linkage, Operand, Program, Rvalue, SrcLoc, StaticData, StaticId, Stmt, Terminator, Ty,
};

use super::compare::Compare;
use super::key::PARTS;
use super::run_with;
use crate::driver::{compile, BuildOptions, Session};

const SOURCE: &str = "class P {\n  constructor(public n: number) {}\n}\n\
    function sum(n: number): number {\n  let s = 0;\n  \
    for (let i = 0; i < n; i++) s += i % 7;\n  \
    if (n > 100) s = 1;\n  return s;\n}\n\
    function again(p: P): number {\n  return sum(p.n) + sum(p.n + 1);\n}\n\
    function shown(i: number): void {\n  const k = i > 3 ? 1 : 2;\n  \
    console.log(k);\n}\n\
    function main() {\n  const p = new P(process.argv.length);\n  \
    shown(again(p));\n}\n";

fn opts(source: &str) -> BuildOptions {
    BuildOptions {
        input: "main.velt".into(),
        root_source: Some(source.into()),
        debug_vars: true,
        target: Some("x86_64-unknown-linux-gnu".into()),
        ..Default::default()
    }
}

/// The program as the build of functions one by one gets it.
fn program(opts: &BuildOptions) -> Program {
    let mut sess = Session::new();
    sess.lowered_only = true;
    compile(&mut sess, opts).unwrap_or_else(|_| panic!("{}", sess.render_diagnostics()))
}

/// The parts of the one function whose symbol has `name` in it, and what was made of it.
fn row(mut program: Program, opts: &BuildOptions, name: &str) -> (Vec<String>, Vec<String>) {
    let comparing = |p: &Program, build: &dyn Fn() -> String| {
        Some(Compare::new(p, &build(), std::path::PathBuf::new()))
    };
    let made = run_with(&mut Session::new(), opts, &mut program, &comparing);
    let (_, compare) = made.unwrap_or_else(|e| panic!("{e:?}"));
    let rows = compare.expect("it was asked for").rows();
    let of = |r: &&String| r.split(' ').next().is_some_and(|s| s.contains(name));
    let found: Vec<&String> = rows.iter().filter(of).collect();
    assert_eq!(found.len(), 1, "{name}");
    let fields: Vec<String> = found[0].split(' ').skip(1).map(String::from).collect();
    (
        fields[..PARTS.len()].to_vec(),
        fields[PARTS.len()..].to_vec(),
    )
}

/// `name` in `a` and `b` differs in `part` alone, and in what is made of it.
fn only(part: &str, name: &str, a: (Program, &BuildOptions), b: (Program, &BuildOptions)) {
    let ((a, a_made), (b, b_made)) = (row(a.0, a.1, name), row(b.0, b.1, name));
    let parts = PARTS.iter().zip(a.iter().zip(&b));
    let other: Vec<&str> = parts
        .filter(|(_, (a, b))| a != b)
        .map(|(p, _)| *p)
        .collect();
    assert_eq!(other, [part]);
    assert_ne!(a_made, b_made, "{part} says nothing the code depends on");
}

/// [`only`] of the program of [`SOURCE`] and the same with `edit` made to it.
fn edited(part: &str, name: &str, edit: impl Fn(&mut Program)) {
    let opts = opts(SOURCE);
    let whole = program(&opts);
    let mut other = whole.clone();
    edit(&mut other);
    only(part, name, (whole, &opts), (other, &opts));
}

fn at(p: &Program, name: &str) -> usize {
    let found = p.funcs.iter().position(|f| f.symbol.contains(name));
    found.unwrap_or_else(|| panic!("no function {name}"))
}

/// The CPU, which is said for the whole build.
#[test]
fn the_build() {
    let base = opts(SOURCE);
    let other = BuildOptions {
        cpu: Some("x86-64-v3".into()),
        ..opts(SOURCE)
    };
    let p = program(&base);
    only("build", "checkCpu", (p.clone(), &base), (p, &other));
}

#[test]
fn the_symbol() {
    edited("symbol", "sum", |p| {
        let i = at(p, "sum");
        p.funcs[i].symbol.push_str("_too");
    });
}

/// C calls it: it stops an unwind.
#[test]
fn the_kind() {
    edited("kind", "sum", |p| {
        let i = at(p, "sum");
        p.funcs[i].stops_unwind = true;
    });
}

/// Another number in it: every other part is as it was.
#[test]
fn the_code() {
    edited("code", "sum", |p| {
        let i = at(p, "sum");
        let mut stmts = p.funcs[i].blocks.iter_mut().flat_map(|b| &mut b.stmts);
        let number = stmts.find_map(|s| match s {
            Stmt::Assign(_, Rvalue::Use(Operand::Const(Const::Float(v), _))) => Some(v),
            _ => None,
        });
        *number.expect("a number") += 3.0;
    });
}

/// What it calls is in another object of the link: a prebuilt one is there or not.
#[test]
fn a_callee_from_another_object() {
    edited("named", "again", |p| {
        let i = at(p, "sum");
        p.funcs[i].linkage = Linkage::Import;
        p.funcs[i].blocks.clear();
        p.funcs[i].locs.clear();
    });
}

/// The name of a variable, which a debugger shows.
#[test]
fn a_variables_name() {
    edited("names", "sum", |p| {
        let i = at(p, "sum");
        let mut locals = p.funcs[i].locals.iter_mut();
        let s = locals.find(|l| l.name.as_deref() == Some("s") && l.debug.is_some());
        s.expect("a variable").name = Some("t".into());
    });
}

#[test]
fn where_a_variable_is_declared() {
    edited("vars", "sum", |p| {
        let i = at(p, "sum");
        let debug = p.funcs[i].locals.iter_mut().find_map(|l| l.debug.as_mut());
        debug.expect("a variable").decl.line += 1;
    });
}

#[test]
fn the_lines() {
    edited("lines", "sum", |p| {
        let i = at(p, "sum");
        let locs = p.funcs[i].locs.iter_mut().flatten().flatten();
        locs.for_each(|at: &mut SrcLoc| at.col += 1);
    });
}

/// The same lines of a file with another path are the same function.
#[test]
fn where_the_file_lies() {
    let opts = opts(SOURCE);
    let here = program(&opts);
    let mut there = here.clone();
    let i = at(&there, "sum");
    let file = there.funcs[i].first_loc().expect("it has lines").file;
    there.files[file as usize] = "/elsewhere/main.velt".into();
    assert_eq!(row(here, &opts, "sum"), row(there, &opts, "sum"));
}

/// Every call passes one small number, or a large one: which way a branch goes is known.
#[test]
fn what_every_call_passes() {
    // With its variables described for a debugger, the passes leave them as they are.
    let opts = BuildOptions {
        debug_vars: false,
        ..opts(&SOURCE.replace("sum(p.n) + sum(p.n + 1)", "sum(40)"))
    };
    let small = program(&opts);
    let mut large = small.clone();
    let i = at(&large, "again");
    let calls = large.funcs[i]
        .blocks
        .iter_mut()
        .filter_map(|b| match &mut b.term {
            Terminator::Call { args, .. } => Some(args),
            _ => None,
        });
    let passed = calls.flatten().find_map(|a| match a {
        Operand::Const(Const::Float(v), _) if *v == 40.0 => Some(v),
        _ => None,
    });
    *passed.expect("a constant") = 4e12;
    only("asked", "sum", (small, &opts), (large, &opts));
}

/// Two statics whose addresses count, with the same contents: which of them the code names next.
#[test]
fn two_statics_alike() {
    let opts = opts(SOURCE);
    let mut one = program(&opts);
    let counted = StaticData {
        bytes: vec![0; 8],
        align: 8,
        ..Default::default()
    };
    let first = one.statics.len() as u32;
    one.statics.extend([counted.clone(), counted]);
    let i = at(&one, "sum");
    let mut two = one.clone();
    for (p, next) in [(&mut one, first), (&mut two, first + 1)] {
        let name = |s: u32| Operand::Const(Const::Static(StaticId(s)), Ty::Ptr);
        let copy = |src: u32| Stmt::MemCopy {
            dst: name(first),
            src: name(src),
            size: 8,
        };
        let f = &mut p.funcs[i];
        f.blocks[0]
            .stmts
            .splice(0..0, [copy(first + 1), copy(next)]);
        if let Some(locs) = f.locs.first_mut() {
            locs.splice(0..0, [None, None]);
        }
    }
    only("same", "sum", (one, &opts), (two, &opts));
}

/// A number known to be whole is written by the integers' formatter, where the program has it.
#[test]
fn which_functions_its_calls_become() {
    let opts = BuildOptions {
        debug_vars: false,
        ..opts(SOURCE)
    };
    let whole = program(&opts);
    let mut without = whole.clone();
    for f in &mut without.funcs {
        let twins = ["intWrite", "wholeNumberWrite"];
        if twins.iter().any(|t| f.symbol.contains(t)) {
            f.symbol.push_str("Elsewhere");
        }
    }
    only("named", "shown", (whole, &opts), (without, &opts));
}
