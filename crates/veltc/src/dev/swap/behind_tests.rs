use velt_vir::vir::{Const, Operand, Program, Rvalue, Stmt};

use super::*;
use crate::dev::handed;

const SOURCE: &str = "class Point { x = 1; }
function told(p: Point): number { return p.x * 4711; }
function broken(): number { throw new Error(\"here\"); }
async function main() {
  const p = new Point();
  const say = () => console.log(told(p));
  say();
  if (p.x > 2) broken();
}
";

thread_local! {
    /// The next version isn't taken in.
    pub(super) static NO_SWAP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

const FLAGS: Report = Report {
    verbose: false,
    details: false,
    hands: true,
    behind: true,
};

/// The version of `dir`'s program as another process hands it over, after `change` of it; the bytes are
/// whole again.
fn handed(dir: &Path, change: impl FnOnce(&mut Program)) -> (BuildOptions, Handed) {
    handed::starts();
    let opts = BuildOptions {
        input: dir.join("main.velt"),
        ..BuildOptions::default()
    };
    let mut sess = cold_session(FLAGS, &Default::default(), &Default::default());
    let mut program = driver::compile_for_jit(&mut sess, &opts).expect("it builds");
    // `change` finds the code it changes in the bodies.
    program.unpack();
    change(&mut program);
    let own = Snapshot::of_build(&sess, &opts.input);
    let bytes = handed::written(
        &program,
        (
            &sess.counted_seed.clone().expect("the counted types"),
            &sess.dev_params,
        ),
        &sess.closures.clone().expect("the closures' numbers"),
        [
            driver::library_checked().as_ref(),
            driver::lasting::library().as_ref(),
        ],
        &crate::dev::read_files(&sess),
        own.own().cloned().collect(),
        [&sess.read_by_generators(), &sess.c_libs, &[]],
    );
    (opts, handed::read(&bytes).expect("whole"))
}

/// Runs a version handed over (its `main` is not called) and checks it once `meanwhile` is done.
fn checked(change: impl FnOnce(&mut Program), meanwhile: impl FnOnce(&Path)) -> (Ended, Carried) {
    checked_with(change, |_| (), meanwhile)
}

/// [`checked`], after `told` changed what goes with the version.
fn checked_with(
    change: impl FnOnce(&mut Program),
    told: impl FnOnce(&mut Handed),
    meanwhile: impl FnOnce(&Path),
) -> (Ended, Carried) {
    checked_of(SOURCE, change, told, meanwhile)
}

fn checked_of(
    source: &str,
    change: impl FnOnce(&mut Program),
    told: impl FnOnce(&mut Handed),
    meanwhile: impl FnOnce(&Path),
) -> (Ended, Carried) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.velt"), source).unwrap();
    let (opts, mut handed) = handed(dir.path(), change);
    told(&mut handed);
    let mut session = DevSession::new(&crate::dev::process_statics::symbol_table());
    session.load(&handed.program).expect("load");
    let mut behind = Behind::of(handed);
    let mut carried = Carried::of_start(Some(&behind), None);
    meanwhile(dir.path());
    let (judge, waiting) = Default::default();
    let how = (&judge, &waiting);
    let ended = check(&mut session, &opts, FLAGS, &mut carried, &mut behind, how);
    (ended, carried)
}

/// Turns the constant 4711 of `told` into another.
fn turned(p: &mut Program) {
    let mut found = 0;
    let stmts = p.funcs.iter_mut().flat_map(|f| &mut f.blocks);
    for stmt in stmts.flat_map(|b| &mut b.stmts) {
        let Stmt::Assign(_, Rvalue::Binary(_, _, Operand::Const(c, _))) = stmt else {
            continue;
        };
        let other = match c {
            Const::Int(n) if *n == 4711 => Const::int(4712),
            Const::Float(x) if *x == 4711.0 => Const::Float(4712.0),
            _ => continue,
        };
        *c = other;
        found += 1;
    }
    assert!(found > 0, "no such constant");
}

/// Puts the code of `told` a line further down.
fn moved(p: &mut Program) {
    let told = p.funcs.iter_mut().filter(|f| f.symbol.contains("told"));
    let places = told.flat_map(|f| f.locs.iter_mut().flatten().flatten());
    assert!(places.map(|at| at.line += 1).count() > 0, "no places");
}

#[test]
fn the_check_behind_finds_the_version_or_says_what_differs() {
    let (ended, carried) = checked(|_| (), |_| ());
    assert_eq!(ended, Ended::Same);
    assert!(carried.kept.is_some() && carried.own.is_some() && carried.dev_program.is_some());

    // In a function of the program's own: said, and what its sources give runs from then on.
    let (ended, carried) = checked(turned, |_| ());
    match &ended {
        Ended::Brought(1, why, Whose::Own) => assert!(why.contains("told"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(carried.kept.is_some() && carried.own.is_some() && carried.dev_program.is_some());

    // The same code and texts, and a line further down in what a debugger is told alone. (With Microsoft's
    // linker a program has no such lines, in either build.)
    if BuildOptions::default().has_line_info() {
        let (ended, _) = checked(moved, |_| ());
        match &ended {
            Ended::Brought(_, why, Whose::Own) => assert!(why.contains("told"), "{why}"),
            other => panic!("{other:?}"),
        }
    }

    // The same code, another line in the message: the sources changed.
    let (ended, carried) = checked(
        |_| (),
        |dir| std::fs::write(dir.join("main.velt"), format!("\n\n{SOURCE}")).unwrap(),
    );
    assert!(matches!(ended, Ended::Superseded(_)), "{ended:?}");
    assert!(carried.kept.is_none() && carried.own.is_none());
}

/// A function of std's that the program calls, by its symbol.
fn of_std(p: &mut Program) -> &mut velt_vir::vir::Function {
    let mut funcs = p.funcs.iter_mut();
    let has_code = |f: &&mut velt_vir::vir::Function| {
        f.symbol.starts_with("_V3std") && f.blocks.iter().any(|b| b.stmts.len() > 1)
    };
    funcs.find(has_code).expect("a function of std's")
}

/// Where the version that runs has something of std its sources don't give, what they give is taken in, and the next
/// save goes on from it. Not where values that live would be of two kinds.
#[test]
fn a_version_is_brought_to_what_its_sources_give() {
    // Its first statement twice. (Its lines, where the program has some, are as many.)
    let twice = |f: &mut velt_vir::vir::Function| {
        let i = f.blocks.iter().position(|b| !b.stmts.is_empty());
        let i = i.expect("statements");
        let stmt = f.blocks[i].stmts[0].clone();
        f.blocks[i].stmts.insert(0, stmt);
        if let Some(at) = f.locs.get_mut(i).filter(|at| !at.is_empty()) {
            at.insert(0, at[0]);
        }
    };
    let (ended, carried) = checked(|p| twice(of_std(p)), |_| ());
    assert!(
        matches!(ended, Ended::Brought(1, _, Whose::Std)),
        "{ended:?}"
    );
    assert!(carried.known && carried.kept.is_some() && carried.dev_program.is_some());

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.velt"), SOURCE).unwrap();
    let (_, plain) = handed(dir.path(), |_| ());
    let mut called = plain.program.clone();
    called.unpack();
    let takes = |f: &&mut velt_vir::vir::Function| !f.params.is_empty();
    let f = called.funcs.iter_mut().find(takes);
    f.expect("a function that takes something").params.pop();
    let (sources, called) = (Whole::of(&plain.program), Whole::of(&called));
    assert!(sources.is_called_as(&sources) && !called.is_called_as(&sources));

    // `main` stays as it already ran, which is said.
    let main = |p: &mut Program| {
        let mut funcs = p.funcs.iter_mut();
        let ran = funcs.find(|f| f.symbol.starts_with("_V4main$poll"));
        twice(ran.expect("main's code"))
    };
    let (ended, carried) = checked(main, |_| ());
    match &ended {
        Ended::Brought(0, why, Whose::Ran) => assert!(why.contains("main"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(carried.known && carried.kept.is_some());

    // Where values that live would be of two kinds there is no swap.
    let rows = |held: &str| {
        format!(
            "function told(): number {{ return 4711; }}
function main() {{ const xs: number[][] = [[1]]; {held} console.log(xs.length + told() * 4711); }}
"
        )
    };
    let seed_of = |source: &str| {
        std::fs::write(dir.path().join("main.velt"), source).unwrap();
        handed(dir.path(), |_| ()).1.seed
    };
    let (plain, counts) = (rows("xs.push([2]);"), rows("const ys = xs; ys.push([2]);"));
    let few = seed_of(&plain);
    // The sources count an array the running version didn't.
    let (ended, carried) = checked_of(&counts, |_| (), |told| told.seed = few, |_| ());
    match &ended {
        Ended::Another(why) => assert!(why.contains("in its sources alone"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(carried.kept.is_none() && carried.own.is_none());
    // Where it can't be swapped in, a function of std's that differs goes on all the same.
    NO_SWAP.set(true);
    let (ended, carried) = checked(|p| twice(of_std(p)), |_| ());
    match &ended {
        Ended::More(why, Whose::Std) => {
            assert!(why.contains("no swap: refused by a test"), "{why}");
        }
        other => panic!("{other:?}"),
    }
    assert!(carried.kept.is_none() && !carried.known && !carried.unlike);
    // So does `main` as it already ran, which is said.
    NO_SWAP.set(true);
    let (ended, _) = checked(main, |_| ());
    assert!(matches!(ended, Ended::More(_, Whose::Ran)), "{ended:?}");
    // One of the program's own that gives another number may not.
    NO_SWAP.set(true);
    let (ended, _) = checked(turned, |_| ());
    match &ended {
        Ended::Another(why) => assert!(why.contains("told"), "{why}"),
        other => panic!("{other:?}"),
    }
}

/// Versions one after another, each handed over to a process of its own: what goes along of their closures is
/// this version's alone, however many functions with closures came and went.
#[test]
fn closures_that_are_gone_are_not_handed_on() {
    let opts = |source: &str| BuildOptions {
        input: PathBuf::from("main.velt"),
        root_source: Some(source.to_string()),
        ..BuildOptions::default()
    };
    let program = |f: &str, body: &str| {
        format!("function {f}(n: number): () => number {{ {body} }}\nfunction main() {{ console.log({f}(1)()); }}\n")
    };
    let nested = "const a = () => { const b = () => n + 1; return b(); }; return a;";
    let mut names = Arc::new(velt_sema::ClosureNames::default());
    let mut next = |source: &str| {
        let mut sess = cold_session(FLAGS, &Default::default(), &names);
        driver::compile_for_jit(&mut sess, &opts(source)).expect("it builds");
        let bytes = sess.closures.expect("the closures' numbers").written();
        names = Arc::new(velt_sema::ClosureNames::read(&bytes).expect("whole"));
        bytes.len()
    };
    let first = next(&program("f0", nested));
    for n in 1..8 {
        assert_eq!(next(&program(&format!("f{n}"), nested)), first, "{n}");
    }
    // The last closure of a function goes, and comes back.
    let none = next("function main() { console.log(1); }\n");
    assert!(none < first);
    assert_eq!(next(&program("f0", nested)), first);
}

/// The same code at other lines is another program: its messages say where it is.
#[test]
fn a_program_whose_lines_moved_is_not_the_one_that_runs() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("main.velt");
    std::fs::write(&file, SOURCE).unwrap();
    let (_, first) = handed(dir.path(), |_| ());
    let mut session = DevSession::new(&crate::dev::process_statics::symbol_table());
    session.load(&first.program).expect("load");
    let whole = Whole::of(&first.program);
    assert_eq!(session.is_running(&first.program, &whole), Ok(()));
    std::fs::write(&file, format!("\n\n{SOURCE}")).unwrap();
    let (_, moved) = handed(dir.path(), |_| ());
    let unlike = session.is_running(&moved.program, &whole).unwrap_err();
    assert!(unlike.iter().any(|f| f.contains("broken")), "{unlike:?}");
}

/// A file that the build before hadn't read: whether it is the same one isn't known, so nobody is told of a
/// fault. A program that is the same is taken all the same.
#[test]
fn a_file_nobody_had_read_is_no_proof_of_a_fault() {
    let unread = |h: &mut Handed| {
        let main = h.files.iter_mut().find(|f| f.path.ends_with("main.velt"));
        main.expect("it is read").contents = None;
    };
    let (ended, _) = checked_with(turned, unread, |_| ());
    match &ended {
        Ended::Superseded(why) => assert!(why.contains("main.velt"), "{why}"),
        other => panic!("{other:?}"),
    }
    let (ended, _) = checked_with(|_| (), unread, |_| ());
    assert_eq!(ended, Ended::Same);
}

/// A file of the program that is gone, or was, by the time the check reads: its sources don't build, and that is
/// nobody's fault but the save's.
#[test]
fn a_file_that_is_gone_is_a_save() {
    let (ended, _) = checked(
        |_| (),
        |dir| std::fs::remove_file(dir.join("main.velt")).unwrap(),
    );
    match &ended {
        Ended::Superseded(why) => assert!(why.contains("main.velt"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_save_stops_the_check_only_for_more_than_bodies() {
    let path = PathBuf::from("/a/main.velt");
    let was = Snapshot::of([(path.as_path(), SOURCE)]);
    let edited = |to: &str| {
        let mut now = was.clone();
        now.replace(&path, to).unwrap();
        edits::located(&was, &now).is_ok()
    };
    assert!(edited(&SOURCE.replace("4711", "4712")));
    assert!(edited(&SOURCE.replace("p.x > 2", "p.x > 3")));
    assert!(!edited(
        &SOURCE.replace("class Point", "class Q {}\nclass Point")
    ));
    let mut now = was.clone();
    assert!(now.replace(Path::new("/a/new.velt"), "").is_none());
}

/// A process that finds std's prebuilt hook objects in the cache, where the one before found none yet, has read
/// the same for its generators: the files of those objects are none of theirs, checked once or in two rounds.
#[test]
fn files_of_hook_objects_are_nothing_a_generator_reads() {
    let mut without = Session::new();
    without.generator_inputs = ["gen", "header"].map(String::from).to_vec();
    let mut with = Session::new();
    with.generator_inputs = ["gen", "gen", "hook", "gen", "hook", "header"]
        .map(String::from)
        .to_vec();
    // (A generator may read one of them too.)
    with.hook_inputs = vec![1..3, 4..5];
    assert_eq!(with.read_by_generators(), without.read_by_generators());
}

/// Nor does the check behind take them for a change of the sources: the program would be built again, and swapped
/// for itself.
#[test]
fn hook_objects_that_came_meanwhile_are_no_other_sources() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.velt"), SOURCE).unwrap();
    let (opts, handed) = handed(dir.path(), |_| ());
    let behind = Behind::of(handed);
    let mut sess = cold_session(FLAGS, &Default::default(), &Default::default());
    driver::compile_for_jit(&mut sess, &opts).expect("it builds");
    assert_eq!(behind.superseded(&sess), None);
    // As `sema_stage` notes the files of an object the first process didn't find.
    let at = sess.generator_inputs.len();
    sess.generator_inputs.push("file\tstd/one.velt".into());
    sess.hook_inputs.push(at..at + 1);
    assert_eq!(behind.superseded(&sess), None);
    // What a generator read besides is one.
    sess.generator_inputs.push("file\tdata.json".into());
    assert!(behind.superseded(&sess).is_some());
}

/// Code of std's hooks that a use taken out left in the program: with the library of them the sources give none of it.
#[test]
fn what_std_left_over_is_not_the_programs_own() {
    let found = |unlike: &[&str]| {
        let mut unlike: Vec<String> = unlike.iter().map(|s| s.to_string()).collect();
        let whose = whose(&mut unlike, |s| {
            s == ENTRY || s.contains("Exit") || s.starts_with("_V4main")
        });
        (whose, unlike.swap_remove(0))
    };
    let (main, entry) = ("_V4main$poll", ENTRY);
    let (exit, heap) = ("_V3stdN11fnPropsExit", velt_vir::heap::ALLOC_WRAPPER);
    assert_eq!(found(&[heap, "_Gdrop_x"]).0, Whose::Std);
    assert_eq!(found(&[exit, heap, entry]).0, Whose::Std);
    // The entry is another for no reason of std's, or `main` is.
    assert_eq!(found(&[heap, entry]), (Whose::Ran, entry.into()));
    assert_eq!(found(&[exit, main, entry]), (Whose::Ran, main.into()));
    // What decides is named first.
    assert_eq!(
        found(&[exit, main, "told", heap]),
        (Whose::Own, "told".into())
    );
}
