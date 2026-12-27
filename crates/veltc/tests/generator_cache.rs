//! The output of source generators is cached (docs/internals/design/source-generators.md
//! "Caching"):
//! a second build reuses it, and a change to the generator's module invalidates it.

use std::path::Path;
use std::process::Command;

fn run(dir: &Path, cache: &Path) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_velt"))
        .arg("run")
        .arg(dir.join("main.velt"))
        // Its own `target/velt`: the tests run at once.
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", cache)
        .output()
        .expect("run velt");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// `velt run main.velt` in `dir` (the path as typed: relative): its output, or its errors.
fn run_relative(dir: &Path, cache: &Path) -> Result<String, String> {
    let out = Command::new(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "main.velt"])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", cache)
        .output()
        .expect("run velt");
    match out.status.success() {
        true => Ok(String::from_utf8_lossy(&out.stdout).into_owned()),
        false => Err(String::from_utf8_lossy(&out.stderr).into_owned()),
    }
}

fn generator(text: &str) -> String {
    format!(
        "import {{ InstanceRequest, Output }} from \"velt/generate\";\n\
         export function hello(req: InstanceRequest, out: Output): void {{\n\
         \x20 out.line(`return ${{out.literal(\"{text} \" + req.model.type(req.args[0]).display)}};`);\n\
         }}\n"
    )
}

#[test]
fn a_changed_generator_is_run_again() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let dir = tmp.path().join("prog");
    let cache = tmp.path().join("cache");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(
        dir.join("main.velt"),
        "declare generated(\"./gen\") function hello<T>(): string;\n\
         class User {}\n\
         function main() { console.log(hello<User>()); }\n",
    )
    .expect("main");
    std::fs::write(dir.join("gen.velt"), generator("hello")).expect("gen");
    assert_eq!(run(&dir, &cache), "hello User\n");
    // A cached result: the same output.
    assert_eq!(run(&dir, &cache), "hello User\n");
    // The generator changed: its output must not come from the cache.
    std::fs::write(dir.join("gen.velt"), generator("goodbye")).expect("gen");
    assert_eq!(run(&dir, &cache), "goodbye User\n");
}

/// Without the build cache the generator host is JIT-compiled in a process of its own: the files
/// it read still reach the program's build stamp, so a changed generator rebuilds the program
/// instead of running the executable of before (#4321).
#[test]
fn a_changed_generator_is_run_again_without_the_build_cache() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let dir = tmp.path().join("prog");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(
        dir.join("main.velt"),
        "declare generated(\"./gen\") function hello<T>(): string;\n\
         class User {}\n\
         function main() { console.log(hello<User>()); }\n",
    )
    .expect("main");
    std::fs::write(dir.join("gen.velt"), generator("hello")).expect("gen");
    let off = Path::new("off");
    assert_eq!(run(&dir, off), "hello User\n");
    // The stamp sits beside the executable, named after it (`main.exe` on Windows).
    let exe = format!("main{}", std::env::consts::EXE_SUFFIX);
    let stamp =
        std::fs::read_to_string(dir.join(format!("target/velt/{exe}.build-stamp"))).expect("stamp");
    let lists = |l: &str| {
        l.starts_with("file ")
            && l.rsplit('\t').next().map(|p| Path::new(p).file_name())
                == Some(Some("gen.velt".as_ref()))
    };
    assert!(
        stamp.lines().any(lists),
        "the stamp lists the generator:\n{stamp}"
    );
    std::fs::write(dir.join("gen.velt"), generator("goodbye")).expect("gen");
    assert_eq!(run(&dir, off), "goodbye User\n");
}

/// Programs run by the same relative path (`velt run main.velt`) from their own directories are
/// different programs to the caches: each gets its own generators' output, and a generator that
/// reads the clock is rejected as when run by its full path.
#[test]
fn programs_at_the_same_relative_path_have_their_own_generators() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let cache = tmp.path().join("cache");
    let main = "declare generated(\"./gen\") function hello<T>(): string;
                class User {}
                function main() { console.log(hello<User>()); }
";
    for (name, text) in [("a", "hello"), ("b", "goodbye"), ("c", "welcome")] {
        let dir = tmp.path().join(name);
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("main.velt"), main).expect("main");
        std::fs::write(dir.join("gen.velt"), generator(text)).expect("gen");
        assert_eq!(
            run_relative(&dir, &cache),
            Ok(format!(
                "{text} User
"
            ))
        );
        // Cached: still this program's.
        assert_eq!(
            run_relative(&dir, &cache),
            Ok(format!(
                "{text} User
"
            ))
        );
    }
    let dir = tmp.path().join("clock");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("main.velt"), main).expect("main");
    std::fs::write(
        dir.join("gen.velt"),
        "import { InstanceRequest, Output } from \"velt/generate\";
         export function hello(req: InstanceRequest, out: Output): void {
           out.line(`return ${out.literal(Date.now().toString())};`);
         }
",
    )
    .expect("gen");
    for _ in 0..2 {
        let err = run_relative(&dir, &cache).expect_err("a generator reading the clock");
        assert!(err.contains("cannot reach the clock"), "{err}");
    }
}

/// A generator that takes a `Mutex` is accepted: a lock's waits (its slow path's sleep on a word,
/// through each OS's C functions) are no input.
#[test]
fn a_generator_that_takes_a_lock_runs() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let dir = tmp.path().join("prog");
    let cache = tmp.path().join("cache");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(
        dir.join("main.velt"),
        "declare generated(\"./gen\") function hello<T>(): string;\n\
         class User {}\n\
         function main() { console.log(hello<User>()); }\n",
    )
    .expect("main");
    std::fs::write(
        dir.join("gen.velt"),
        "import { InstanceRequest, Output } from \"velt/generate\";\n\
         export function hello(req: InstanceRequest, out: Output): void {\n\
         \x20 const m = shared(new Mutex<number>(1));\n\
         \x20 const n = m.with((v) => v + 1);\n\
         \x20 out.line(`return ${out.literal(n.toString() + \" \" + req.model.type(req.args[0]).display)};`);\n\
         }\n",
    )
    .expect("gen");
    assert_eq!(run_relative(&dir, &cache), Ok("2 User\n".to_string()));
}

/// The generator module resolves to another file (`./gen` was `gen/index.velt`; a `gen.velt` added
/// next to it wins): the cached output and the offered code are stale.
#[test]
fn a_generator_that_resolves_to_another_file_is_run_again() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let dir = tmp.path().join("prog");
    let cache = tmp.path().join("cache");
    std::fs::create_dir_all(dir.join("gen")).expect("dir");
    std::fs::write(
        dir.join("main.velt"),
        "declare generated(\"./gen\") function hello<T>(): string;\n\
         class User {}\n\
         function main() { console.log(hello<User>()); }\n",
    )
    .expect("main");
    std::fs::write(dir.join("gen").join("index.velt"), generator("hello")).expect("gen");
    assert_eq!(run(&dir, &cache), "hello User\n");
    assert_eq!(run(&dir, &cache), "hello User\n");
    std::fs::write(dir.join("gen.velt"), generator("goodbye")).expect("gen");
    assert_eq!(run(&dir, &cache), "goodbye User\n");
}

/// An instance a generator refuses (`JSON.stringify` of a `Promise<i32>`) is reported once,
/// also when later rounds of generating (generic methods reached through an interface) ask
/// for it again.
#[test]
fn a_refused_instance_is_reported_once() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let main = tmp.path().join("main.velt");
    std::fs::write(
        &main,
        "interface Q { query<P>(sql: string, params: P): Promise<string>; }\n\
         class Client implements Q {\n\
         \x20 async query<P>(sql: string, params: P): Promise<string> { return sql + JSON.stringify(params); }\n\
         }\n\
         function f(p: shared<i64>) { console.log(JSON.stringify(p)); }\n\
         async function main() {\n\
         \x20 const c = new Client();\n\
         \x20 console.log(await c.query(\"x\", [1]));\n\
         \x20 const q: Q = c;\n\
         \x20 console.log(await q.query(\"y\", \"s\"));\n\
         }\n",
    )
    .expect("main");
    let out = Command::new(env!("CARGO_BIN_EXE_velt"))
        .arg("check")
        .arg(&main)
        .current_dir(tmp.path())
        .env("VELT_BUILD_CACHE", tmp.path().join("cache"))
        .output()
        .expect("run velt");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let reports = stderr.matches("`shared<i64>` has no JSON form").count();
    assert_eq!(reports, 1, "{stderr}");
    // The refused instance is the program's only error: the rest checks, so the later rounds
    // (the generic method reached through `Q`) run.
    assert_eq!(stderr.matches("error: ").count(), 1, "{stderr}");
}

/// A generator that lists a type's fields: its output changes when the type does.
const FIELDS: &str = "import { InstanceRequest, Output } from \"velt/generate\";\n\
     export function fields(req: InstanceRequest, out: Output): void {\n\
     \x20 const t = req.model.type(req.args[0]);\n\
     \x20 const names: string[] = [];\n\
     \x20 for (const f of t.fields) { names.push(f.name); }\n\
     \x20 out.line(`return ${out.literal(t.display + \": \" + names.join(\",\"))};`);\n\
     }\n";

fn program(types: &str, uses: &str) -> String {
    format!(
        "declare generated(\"./gen\") function fields<T>(): string;\n\
         {types}\n\
         function main() {{ {uses} }}\n"
    )
}

/// The second build is offered the first one's generated code: it is used only while the types
/// it was generated for are unchanged (their fingerprints), and dropped without a word when it
/// no longer compiles.
#[test]
fn offered_code_is_used_only_while_it_fits() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let dir = tmp.path().join("prog");
    let cache = tmp.path().join("cache");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("gen.velt"), FIELDS).expect("gen");
    let main = dir.join("main.velt");
    let write = |text: String| std::fs::write(&main, text).expect("main");
    write(program(
        "class User { name = \"\"; }\nclass Admin { level = 1; }",
        "console.log(fields<User>()); console.log(fields<Admin>());",
    ));
    assert_eq!(run(&dir, &cache), "User: name\nAdmin: level\n");
    // A field added: the offered code for `User` still compiles, but is stale.
    write(program(
        "class User { name = \"\"; age = 0; }\nclass Admin { level = 1; }",
        "console.log(fields<User>()); console.log(fields<Admin>());",
    ));
    assert_eq!(run(&dir, &cache), "User: name,age\nAdmin: level\n");
    // `Admin` gone: the offered code that names it does not compile, and is not reported.
    write(program(
        "class User { name = \"\"; age = 0; }",
        "console.log(fields<User>());",
    ));
    assert_eq!(run(&dir, &cache), "User: name,age\n");
    // A new instance the offer does not hold.
    write(program(
        "class User { name = \"\"; age = 0; }\nclass Team { size = 2; }",
        "console.log(fields<User>()); console.log(fields<Team>());",
    ));
    assert_eq!(run(&dir, &cache), "User: name,age\nTeam: size\n");
}

/// The order a type's literals write its keys in is part of the fingerprint of the types a
/// generated `JSON.stringify` writer was made for (#1593): when only a literal's order changes,
/// the next build with the same cache writes the keys in the new order, as `Object.keys` lists
/// them, also through a type that holds it.
#[test]
fn offered_code_follows_a_changed_key_order() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let dir = tmp.path().join("prog");
    let cache = tmp.path().join("cache");
    std::fs::create_dir_all(&dir).expect("dir");
    let main = dir.join("main.velt");
    let write = |literal: &str| {
        let src = format!(
            "interface P {{ a: number; b: number; }}\n\
             interface Q {{ inner: P; }}\n\
             function mk(): P {{ return {literal}; }}\n\
             function main() {{\n\
             \x20 const p = mk();\n\
             \x20 const q: Q = {{ inner: p }};\n\
             \x20 console.log(JSON.stringify(p), Object.keys(p).join(\",\"), JSON.stringify(q));\n\
             }}\n"
        );
        std::fs::write(&main, src).expect("main");
    };
    let moved = "{\"b\":1,\"a\":2} b,a {\"inner\":{\"b\":1,\"a\":2}}\n";
    let kept = "{\"a\":2,\"b\":1} a,b {\"inner\":{\"a\":2,\"b\":1}}\n";
    write("{ b: 1, a: 2 }");
    assert_eq!(run(&dir, &cache), moved);
    write("{ a: 2, b: 1 }");
    assert_eq!(run(&dir, &cache), kept);
    write("{ b: 1, a: 2 }");
    assert_eq!(run(&dir, &cache), moved);
}

/// `velt check -v main.velt` in `dir`: how many times the program was checked.
fn checks(dir: &Path, cache: &Path) -> usize {
    checks_with(dir, cache, false)
}

/// `checks`, with every std module loaded (`VELT_STD_SUMMARY_EAGER`) when `whole_std`.
fn checks_with(dir: &Path, cache: &Path, whole_std: bool) -> usize {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["check", "-v", "main.velt"])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", cache);
    if whole_std {
        cmd.env("VELT_STD_SUMMARY_EAGER", "1");
    }
    let out = cmd.output().expect("run velt");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    (stderr.lines())
        .filter(|l| l.starts_with("velt: sema"))
        .count()
}

/// A program that needs an instance its offer does not hold is checked again without the offer,
/// and that check's code is offered next time in place of the old offer: the build after it is
/// one check again, not two for as long as the cache lives.
#[test]
fn an_offer_that_no_longer_covers_the_program_is_replaced() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let dir = tmp.path().join("prog");
    let cache = tmp.path().join("cache");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("gen.velt"), FIELDS).expect("gen");
    let main = dir.join("main.velt");
    let write = |text: String| std::fs::write(&main, text).expect("main");
    write(program(
        "class User { name = \"\"; }",
        "console.log(fields<User>());",
    ));
    assert_eq!(checks(&dir, &cache), 1);
    assert_eq!(checks(&dir, &cache), 1, "the offer covers the program");
    write(program(
        "class User { name = \"\"; }\nclass Team { size = 2; }",
        "console.log(fields<User>()); console.log(fields<Team>());",
    ));
    assert_eq!(checks(&dir, &cache), 2, "the offer lacks `Team`'s instance");
    assert_eq!(checks(&dir, &cache), 1, "the new offer has it");
}

/// A check that loads every std module needs other instances than one that loads std on
/// demand (std's own bodies need theirs): each keeps its own offer, so alternating them is one
/// check each, not two each as they replace each other's offer.
#[test]
fn checks_of_all_std_and_of_std_on_demand_keep_their_own_offers() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let dir = tmp.path().join("prog");
    let cache = tmp.path().join("cache");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("gen.velt"), FIELDS).expect("gen");
    let main = program(
        "class User { name = \"\"; }",
        "console.log(fields<User>());",
    );
    std::fs::write(dir.join("main.velt"), main).expect("main");
    for whole_std in [false, true, false, true] {
        assert_eq!(
            checks_with(&dir, &cache, whole_std),
            1,
            "whole std: {whole_std}"
        );
    }
}

/// `velt check` in a package checks its tests too, which need instances the program doesn't: it and
/// `velt build` keep offers of their own, so going back and forth between them is one check each,
/// not two each as they replace each other's offer.
#[test]
fn a_packages_check_and_its_build_keep_their_own_offers() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let dir = tmp.path().join("prog");
    let cache = tmp.path().join("cache");
    for d in ["src", "tests"] {
        std::fs::create_dir_all(dir.join(d)).expect("dir");
    }
    let write = |name: &str, text: String| std::fs::write(dir.join(name), text).expect(name);
    write(
        "package.velt",
        "import type { Package } from \"velt/package\";\n\
         export const pkg: Package = { name: \"prog\", version: \"0.1.0\" };\n"
            .into(),
    );
    write("src/gen.velt", FIELDS.into());
    let main = program(
        "class User { name = \"\"; }",
        "console.log(fields<User>());",
    );
    write(
        "tests/team.test.velt",
        main.replace("\"./gen\"", "\"../src/gen\"")
            .replace("User", "Team")
            .replace("function main", "export function test_team"),
    );
    let checks = |command: &str, edit: usize| {
        // An edit, so that a build doesn't find its own output.
        write("src/main.velt", format!("{main}// {edit}\n"));
        let out = Command::new(env!("CARGO_BIN_EXE_velt"))
            .args([command, "-v"])
            .current_dir(&dir)
            .env("VELT_BUILD_CACHE", &cache)
            .output()
            .expect("run velt");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{stderr}");
        (stderr.lines())
            .filter(|l| l.starts_with("velt: sema"))
            .count()
    };
    for (edit, command) in ["check", "build", "check", "build"].into_iter().enumerate() {
        assert_eq!(checks(command, edit), 1, "velt {command}, edit {edit}");
    }
}

/// Instances that need code are generated during the check that finds them, and their code is
/// added to that check: a program with generated functions is checked once, as one without
/// (docs/internals/design/source-generators.md "Compilation").
#[test]
fn generated_code_is_added_to_the_check_that_needs_it() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let dir = tmp.path().join("prog");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("gen.velt"), FIELDS).expect("gen");
    std::fs::write(
        dir.join("main.velt"),
        program(
            "class User { name = \"\"; }",
            "console.log(fields<User>()); console.log(fields<User[]>());",
        ),
    )
    .expect("main");
    let out = Command::new(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "-v"])
        .arg(dir.join("main.velt"))
        .current_dir(&dir)
        .env("VELT_BUILD_CACHE", tmp.path().join("cache"))
        .output()
        .expect("run velt");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    let checks = stderr
        .lines()
        .filter(|l| l.starts_with("velt: sema"))
        .count();
    assert_eq!(
        checks, 1,
        "one check, the generators run inside it:\n{stderr}"
    );
    assert!(
        stderr.lines().any(|l| l.starts_with("velt: generate")),
        "{stderr}"
    );
}

/// What std code that generated code calls needs is generated with it: `deepEqual` of maps and
/// records (through `Map`'s `deepEquals`, which compares keys and values with generated
/// functions) is generated in one run of the generator, and so checked in one round.
#[test]
fn comparisons_of_maps_are_generated_in_one_run() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let dir = tmp.path().join("prog");
    let emitted = tmp.path().join("emitted");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(
        dir.join("main.velt"),
        "type Inner = { x: number; m: Map<string, number>; r: Record<string, boolean[]> };\n\
         function main() {\n\
         \x20 const a: Inner = { x: 1, m: new Map([[\"a\", 1]]), r: { k: [true] } };\n\
         \x20 const b: Inner = { x: 1, m: new Map([[\"a\", 1]]), r: { k: [true] } };\n\
         \x20 console.log(deepEqual(a, b));\n\
         }\n",
    )
    .expect("main");
    let out = Command::new(env!("CARGO_BIN_EXE_velt"))
        .arg("run")
        .arg(dir.join("main.velt"))
        .current_dir(&dir)
        .env("VELT_BUILD_CACHE", tmp.path().join("cache"))
        .env("VELT_EMIT_GENERATED", &emitted)
        .output()
        .expect("run velt");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "true\n");
    let mut runs: Vec<String> = std::fs::read_dir(emitted.join("std/lang/equal/generated"))
        .expect("emitted modules")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    runs.sort();
    assert_eq!(runs, ["1.velt"], "one run of the generator");
}

/// Generated comparisons report no call site (they never panic): each is one function, not a
/// copy per call site as a std function that panics gets (velt_vir `track_caller`). An array
/// loop counts in `usize`: a `number` index would call `floatIndex`, which panics.
#[test]
fn generated_comparisons_are_not_copied_per_call_site() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let main = tmp.path().join("main.velt");
    std::fs::write(
        &main,
        "function main() {\n\
         \x20 const a: number[] = [1, 2, 3];\n\
         \x20 const b: number[] = [1, 2, 3];\n\
         \x20 console.log(deepEqual(a, b));\n\
         \x20 console.log(deepEqual([a], [b]));\n\
         }\n",
    )
    .expect("main");
    let out = Command::new(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--emit", "vir"])
        .arg(&main)
        .current_dir(tmp.path())
        .env("VELT_BUILD_CACHE", tmp.path().join("cache"))
        .output()
        .expect("run velt");
    let vir = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(vir.contains("equalByContent"), "{vir}");
    let copies: Vec<&str> = (vir.lines())
        .filter(|l| l.contains("equalBy") && l.contains("_L"))
        .collect();
    assert!(copies.is_empty(), "{copies:#?}");
}

/// A type with an error in it (an unknown name) is reported once, where it is written: no
/// generator is asked about it (`JSON.parse`'s and `JSON.stringify`'s reported it as "`_` has no
/// JSON form" before the real error). A tuple with an array rest: a mutable one is not supported
/// (#4885), and a `readonly` one whose element type is unknown has only that error.
#[test]
fn a_type_with_an_error_reaches_no_generator() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let main = tmp.path().join("main.velt");
    std::fs::write(
        &main,
        "type W = { s: Nope };\n\
         type T = [number, ...Missing[]];\n\
         type R = readonly [number, ...Absent[]];\n\
         function main() {\n\
         \x20 const w = JSON.parse<W>(\"{}\");\n\
         \x20 console.log(JSON.stringify(w), deepEqual(w, w));\n\
         \x20 const t = JSON.parse<T>(\"[1]\");\n\
         \x20 console.log(JSON.stringify(t));\n\
         \x20 const r = JSON.parse<R>(\"[1]\");\n\
         \x20 console.log(JSON.stringify(r), deepEqual(r, r));\n\
         }\n",
    )
    .expect("main");
    let out = Command::new(env!("CARGO_BIN_EXE_velt"))
        .arg("check")
        .arg(&main)
        .current_dir(tmp.path())
        .env("VELT_BUILD_CACHE", tmp.path().join("cache"))
        .output()
        .expect("run velt");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains("cannot find type `Nope`"), "{stderr}");
    assert!(
        stderr.contains("is only supported as a `readonly` one"),
        "{stderr}"
    );
    assert!(stderr.contains("cannot find type `Absent`"), "{stderr}");
    assert!(!stderr.contains("JSON form"), "{stderr}");
}

/// `velt <args>` in a new project `dir` whose `main.velt` asks `gen.velt` for `hello<User>()`, with
/// `env` set: whether it succeeded, and its stdout and stderr.
fn velt_in(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> (bool, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"));
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run velt");
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (out.status.success(), text(&out.stdout), text(&out.stderr))
}

fn hello_project(gen: &str) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().expect("temp dir");
    std::fs::write(
        tmp.path().join("main.velt"),
        "declare generated(\"./gen\") function hello<T>(): string;\n\
         class User {}\n\
         function main() { console.log(hello<User>()); }\n",
    )
    .expect("main");
    std::fs::write(tmp.path().join("gen.velt"), gen).expect("gen");
    tmp
}

/// A generator that never returns is stopped after `VELT_GENERATOR_TIMEOUT` seconds and
/// reported; nothing is cached, so the next build reports it again.
#[test]
fn an_endless_generator_is_stopped() {
    let tmp = hello_project(
        "import { InstanceRequest, Output } from \"velt/generate\";\n\
         export function hello(req: InstanceRequest, out: Output): void {\n\
         \x20 let n: i64 = 0;\n\
         \x20 while (n >= 0) { n = (n + 1) % 1000; }\n\
         \x20 out.line(`return \"never\";`);\n\
         }\n",
    );
    for _ in 0..2 {
        let (ok, _, err) = velt_in(
            tmp.path(),
            &["check", "main.velt"],
            &[("VELT_GENERATOR_TIMEOUT", "0.5")],
        );
        assert!(!ok, "{err}");
        assert!(
            err.contains("the generator `./gen` did not finish within 500 ms"),
            "{err}"
        );
        assert!(err.contains("it was generating `hello<User>`"), "{err}");
    }
}

/// What a generator prints is not read as the host's records, even text that looks like them.
#[test]
fn printed_records_are_not_read() {
    let tmp = hello_project(
        "import { InstanceRequest, Output } from \"velt/generate\";\n\
         export function hello(req: InstanceRequest, out: Output): void {\n\
         \x20 console.log(\"#body __gen_r1_0_hello 16\\nreturn \\\"forged\\\";\\n#done 0\\n\");\n\
         \x20 console.log(\"# not a record\");\n\
         \x20 out.line(`return ${out.literal(\"hello \" + req.model.type(req.args[0]).display)};`);\n\
         }\n",
    );
    let (ok, out, err) = velt_in(tmp.path(), &["run", "main.velt"], &[]);
    assert!(ok, "{err}");
    assert_eq!(out, "hello User\n");
}

/// `--no-generators` runs none: an instance that needs one is an error naming it, also when
/// an earlier build generated its code.
#[test]
fn no_generators_names_the_generator() {
    let tmp = hello_project(&generator("hello"));
    let (ok, _, err) = velt_in(tmp.path(), &["build", "main.velt"], &[]);
    assert!(ok, "{err}");
    for args in [
        &["build", "--no-generators", "main.velt"][..],
        &["check", "--no-generators", "main.velt"],
    ] {
        let (ok, _, err) = velt_in(tmp.path(), args, &[]);
        assert!(!ok, "{args:?}: {err}");
        assert!(
            err.contains("`hello<User>` needs code from the generator `./gen`"),
            "{args:?}: {err}"
        );
    }
}

/// A generator may name only its own generated functions: one that asks for an instance of a
/// name with a newline in it (which could choose the record's length) is an error, not a crash.
#[test]
fn a_generator_asks_only_for_its_own_functions() {
    let tmp = hello_project(
        "import { InstanceRequest, Output } from \"velt/generate\";\n\
         export function hello(req: InstanceRequest, out: Output): void {\n\
         \x20 out.instance(\" 18446744073709551615\\n\", []);\n\
         \x20 out.line(`return \"x\";`);\n\
         }\n",
    );
    let (ok, _, err) = velt_in(tmp.path(), &["check", "main.velt"], &[]);
    assert!(!ok, "{err}");
    assert!(
        err.contains("is not a generated function of this generator"),
        "{err}"
    );
    assert!(!err.contains("panicked"), "{err}");
}

/// A generator that prints without end is stopped once it wrote 128 MB.
#[test]
fn a_generator_that_prints_too_much_is_stopped() {
    let tmp = hello_project(
        "import { InstanceRequest, Output } from \"velt/generate\";\n\
         export function hello(req: InstanceRequest, out: Output): void {\n\
         \x20 const line = \"x\".repeat(1 << 20);\n\
         \x20 let n: i64 = 0;\n\
         \x20 while (n >= 0) { console.log(line); n = (n + 1) % 1000; }\n\
         \x20 out.line(`return \"never\";`);\n\
         }\n",
    );
    let (ok, _, err) = velt_in(tmp.path(), &["check", "main.velt"], &[]);
    assert!(!ok, "{err}");
    assert!(
        err.contains("wrote more than 128 MB to its standard output"),
        "{err}"
    );
}

/// A generator whose imports reach a path with a line break: its host's build stamp never
/// matches, and what it read isn't known. The program's stamp must then never match either, or
/// an edited generator leaves the program it made.
#[cfg(unix)]
#[test]
fn a_generator_whose_inputs_are_not_known_is_run_every_time() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let dir = tmp.path().join("prog");
    let cache = tmp.path().join("cache");
    std::fs::create_dir_all(dir.join("h\ni")).expect("dir");
    std::fs::write(
        dir.join("main.velt"),
        "declare generated(\"./gen\") function hello<T>(): string;\n\
         class User {}\n\
         function main() { console.log(hello<User>()); }\n",
    )
    .expect("main");
    let gen = |extra: &str| {
        format!(
            "import {{ InstanceRequest, Output }} from \"velt/generate\";\n\
             import {{ word }} from \"./h\\ni/text\";\n\
             export function hello(req: InstanceRequest, out: Output): void {{\n\
             \x20 out.line(`return ${{out.literal(word + \"{extra} \" + req.model.type(req.args[0]).display)}};`);\n\
             }}\n"
        )
    };
    let text = dir.join("h\ni").join("text.velt");
    std::fs::write(&text, "export const word = \"one\";\n").expect("text");
    std::fs::write(dir.join("gen.velt"), gen("")).expect("gen");
    assert_eq!(run(&dir, &cache), "one User\n");
    assert_eq!(run(&dir, &cache), "one User\n");
    // An edit behind the line break, and one to the generator itself.
    std::fs::write(&text, "export const word = \"two\";\n").expect("text");
    assert_eq!(run(&dir, &cache), "two User\n");
    std::fs::write(dir.join("gen.velt"), gen("three")).expect("gen");
    assert_eq!(run(&dir, &cache), "twothree User\n");
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("dir");
    for entry in std::fs::read_dir(from).expect("read dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_tree(&path, &to.join(entry.file_name()));
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).expect("copy");
        }
    }
}

/// `velt run main.velt` in `dir` with `$VELT_STD` at `std`: its output.
fn run_with_std(dir: &Path, cache: &Path, std: &Path) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_velt"))
        .arg("run")
        .arg(dir.join("main.velt"))
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", cache)
        .env("VELT_STD", std)
        .output()
        .expect("run velt");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Two std trees that differ in a module a generator imports (#4209): a build that switches
/// `$VELT_STD` from one to the other runs the generator again. The files the first build
/// recorded are the other tree's and unchanged, so neither the offer nor the output of the
/// first tree may serve the second.
#[test]
fn a_build_with_another_std_tree_runs_its_generators_again() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let dir = tmp.path().join("prog");
    let cache = tmp.path().join("cache");
    std::fs::create_dir_all(&dir).expect("dir");
    let std_of = |name: &str, word: &str| {
        let std = tmp.path().join(name).join("std");
        copy_tree(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
            &std,
        );
        std::fs::create_dir_all(std.join("zz_word")).expect("dir");
        let text = format!("export const word = \"{word}\";\n");
        std::fs::write(std.join("zz_word").join("index.velt"), text).expect("word");
        std
    };
    let one = std_of("a", "one");
    let two = std_of("b", "two");
    std::fs::write(
        dir.join("main.velt"),
        "declare generated(\"./gen\") function hello<T>(): string;\n\
         class User {}\n\
         function main() { console.log(hello<User>()); }\n",
    )
    .expect("main");
    std::fs::write(
        dir.join("gen.velt"),
        "import { InstanceRequest, Output } from \"velt/generate\";\n\
         import { word } from \"velt/zz_word\";\n\
         export function hello(req: InstanceRequest, out: Output): void {\n\
         \x20 out.line(`return ${out.literal(word + \" \" + req.model.type(req.args[0]).display)}`);\n\
         }\n",
    )
    .expect("gen");
    assert_eq!(run_with_std(&dir, &cache, &one), "one User\n");
    assert_eq!(run_with_std(&dir, &cache, &one), "one User\n");
    assert_eq!(run_with_std(&dir, &cache, &two), "two User\n");
    assert_eq!(run_with_std(&dir, &cache, &one), "one User\n");
}

/// Programs that call different parts of std's JSON generators (`JSON.parse` alone,
/// `JSON.stringify` alone, both) share one generator host: a function std declares brings every
/// generated function of its module, so the host is built once per cache, not once per subset.
#[test]
fn std_s_json_generators_share_one_host() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let cache = tmp.path().join("cache");
    let programs = [
        (
            "parse",
            "const p = JSON.parse<P>(\"{\\\"x\\\":1}\");\n  console.log(p.x);",
            "1\n",
        ),
        (
            "stringify",
            "console.log(JSON.stringify<P>(new P()));",
            "{\"x\":0}\n",
        ),
        (
            "both",
            "const p = JSON.parse<P>(\"{\\\"x\\\":2}\");\n  console.log(JSON.stringify(p));",
            "{\"x\":2}\n",
        ),
    ];
    for (name, body, out) in programs {
        let dir = tmp.path().join(name);
        std::fs::create_dir_all(&dir).expect("dir");
        let src = format!("class P {{ x: i64 = 0; }}\nfunction main() {{\n  {body}\n}}\n");
        std::fs::write(dir.join("main.velt"), src).expect("main");
        assert_eq!(run(&dir, &cache), out, "{name}");
        let hosts = std::fs::read_dir(cache.join("generate-host"))
            .expect("hosts")
            .count();
        assert_eq!(hosts, 1, "{name}: one host");
    }
}

/// A build cache whose hosts can't be written (a read-only disk): the host is compiled in memory.
#[test]
fn a_program_builds_where_no_host_can_be_kept() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let cache = tmp.path().join("cache");
    std::fs::create_dir_all(&cache).expect("cache");
    // A file in the directory's place refuses every user, root too.
    std::fs::write(cache.join("generate-host"), "").expect("file");
    let src =
        "class P { x: i64 = 0; }\nfunction main() {\n  console.log(JSON.stringify(new P()));\n}\n";
    std::fs::write(tmp.path().join("main.velt"), src).expect("main");
    assert_eq!(run(tmp.path(), &cache), "{\"x\":0}\n");
}

/// `velt run main.velt` in `dir`, with std's prebuilt objects used, made where they are missing
/// (`fill`), or left out (`0`).
fn run_with_objects(dir: &Path, cache: &Path, hooks: &str) -> Result<String, String> {
    let out = Command::new(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "main.velt"])
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", cache)
        .env("VELT_PREBUILT_HOOKS", hooks)
        .env("VELT_STD_OBJECT_STATS", "1")
        .output()
        .expect("run velt");
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    match out.status.success() {
        true => Ok(format!("{}{err}", String::from_utf8_lossy(&out.stdout))),
        false => Err(err),
    }
}

/// A generator's host links std's prebuilt objects, and what its generators reach through one is known
/// as when std is compiled into the host: refused with the same words, before and after the objects
/// are there, and one that reaches nothing runs.
#[test]
fn what_a_generator_reaches_is_the_same_through_prebuilt_objects() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let cache = tmp.path().join("cache");
    let main = "declare generated(\"./gen\") function hello<T>(): string;
                class User {}
                function main() { console.log(hello<User>()); }
";
    let cases = [
        ("clock", "", "Date.now().toString()"),
        ("timer", "", "performance.now().toString()"),
        ("random", "", "Math.random().toString()"),
        (
            "uuid",
            "import { uuidv4 } from \"velt/random/uuid\";",
            "uuidv4()",
        ),
        (
            "file",
            "import { readFileSync } from \"velt/fs\";",
            "readFileSync(\"gen.velt\")",
        ),
        (
            "exists",
            "import { existsSync } from \"velt/fs\";",
            "`${existsSync(\"gen.velt\")}`",
        ),
        ("env", "", "process.env.HOME ?? \"\""),
        (
            "pure",
            "",
            "[\"b\", \"a\"].sort().map((s) => s.toUpperCase() + (1.5).toFixed(2)).join(\",\")",
        ),
    ];
    for (name, import, value) in cases {
        let dir = tmp.path().join(name);
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("main.velt"), main).expect("main");
        let gen = |mark: &str| {
            let text = format!(
                "// {mark}
{import}
import {{ InstanceRequest, Output }} from \"velt/generate\";
export function hello(req: InstanceRequest, out: Output): void {{
  out.line(`return ${{out.literal({value})}};`);
}}
"
            );
            std::fs::write(dir.join("gen.velt"), text).expect("gen");
        };
        // The reason alone: the report's other lines say what was found.
        let said = |r: Result<String, String>| match r {
            Ok(_) => "runs".to_string(),
            Err(e) => (e.lines().find(|l| l.contains("cannot reach")))
                .unwrap_or(&e)
                .to_string(),
        };
        gen("compiled in");
        let whole = said(run_with_objects(&dir, &cache, "0"));
        gen("filled");
        let filled = said(run_with_objects(&dir, &cache, "fill"));
        gen("linked");
        let linked = run_with_objects(&dir, &cache, "1");
        if let Ok(out) = &linked {
            assert!(out.contains("object found"), "{name}: {out}");
        }
        let linked = said(linked);
        assert_eq!(whole == "runs", name == "pure", "{name}: {whole}");
        assert_eq!(
            whole.contains("cannot reach"),
            name != "pure",
            "{name}: {whole}"
        );
        assert_eq!((&filled, &linked), (&whole, &whole), "{name}");
    }
}
