//! The std modules small programs load, and those they load for a word their code says
//! (std/prelude/global, `// load when`),
//! in a program with a generated function (velt_loader `globals::LaterGlobals`): only those its
//! modules or the code the generator really wrote mention.

use std::path::Path;

mod no_window;
mod objects_of;
mod test_dir;

/// `velt <args> main.velt` with the files `files` in `dir`: its output and what it said.
fn velt(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> (String, String) {
    output(command(dir, args, envs))
}

fn command(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> std::process::Command {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(args)
        .arg("main.velt")
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_UNITS_DISK", dir.join("units"))
        .envs(envs.iter().copied())
        .current_dir(dir);
    cmd
}

fn output(mut cmd: std::process::Command) -> (String, String) {
    let out = cmd.output().unwrap();
    let (stdout, stderr) = (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    );
    assert!(out.status.success(), "{stdout}{stderr}");
    (stdout, stderr)
}

/// How many lines of std a check of `main` loads.
fn std_lines(dir: &Path, main: &str) -> u64 {
    std::fs::write(dir.join("main.velt"), main).unwrap();
    let (_, said) = velt(dir, &["check", "-v"], &[]);
    lines_loaded(&said)
}

fn lines_loaded(said: &str) -> u64 {
    let line = said.lines().find(|l| l.ends_with(" std lines loaded"));
    let line = line.unwrap_or_else(|| panic!("no count: {said}"));
    let count = line.trim_start_matches("velt: ").split(' ').next();
    count.unwrap().parse().unwrap()
}

/// Compare one target everywhere, without a prepared unit whose files can stay unread.
/// The ceilings allow two percent growth over the loaded lines beside each program.
#[test]
fn small_programs_load_only_the_std_modules_they_need() {
    let tmp = test_dir::TestDir::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bench = root.join("bench/build/programs");
    let regex = tmp.path().join("regex.velt");
    std::fs::write(&regex, "console.log(/ab+c/.test(\"abbbc\"));\n").unwrap();
    // A debug compiler also loads the checking allocator. Its imports overlap a different
    // part of what each program already loads, so count both configurations per program.
    for (program, release, debug) in [
        (bench.join("hello.velt"), 26_985, 28_090),
        (bench.join("sync_fs.velt"), 41_795, 42_880),
        (bench.join("async_fs.velt"), 77_778, 78_863),
        (regex, 51_925, 53_010),
        (root.join("examples/http_hello.velt"), 142_382, 143_425),
    ] {
        let baseline = if cfg!(debug_assertions) {
            debug
        } else {
            release
        };
        let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(["check", "-v", "--target", "x86_64-unknown-linux-gnu"])
            .arg(&program)
            .current_dir(tmp.path())
            .env("VELT_HOME", tmp.path().join("home"))
            .env("VELT_BUILD_CACHE", "off")
            .env("VELT_UNITS", "off")
            .env("VELT_PREBUILT_HOOKS", "0")
            .env_remove("VELT_EAGER_STD")
            .env_remove("VELT_CHECK_ALL_STD");
        let (_, said) = output(cmd);
        let count = lines_loaded(&said);
        let limit = baseline * 102 / 100;
        assert!(
            count <= limit,
            "{} loaded {count} lines of std (limit {limit}). Check the new imports from \
             std/prelude/index.velt and std/lang/hooks/index.velt, then follow the program's \
             imports. Use velt check -v with VELT_UNITS=off to measure each change.",
            program.display()
        );
    }
}

/// An array of numbers needs array methods, but none of the encoders a Buffer
/// can name. Check the files a build loaded, even if it drops the code later.
#[test]
fn numbers_in_an_any_leave_the_buffer_encoders_unloaded() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    std::fs::write(
        dir.join("main.velt"),
        "const a: any = [104, 105]; console.log(a.toString());\n",
    )
    .unwrap();
    let mut cmd = command(dir, &["build", "-o", "main"], &[("VELT_UNITS", "off")]);
    cmd.env_remove("VELT_BUILD_STAMP")
        .env_remove("VELT_EAGER_STD")
        .env_remove("VELT_CHECK_ALL_STD");
    output(cmd);
    let stamp = format!("main{}.build-stamp", std::env::consts::EXE_SUFFIX);
    let stamp = objects_of::dir(dir, "main").join(stamp);
    let stamp = std::fs::read_to_string(stamp).unwrap();
    let loaded = |name: &str| {
        stamp
            .lines()
            .any(|l| l.starts_with("file ") && l.ends_with(name))
    };
    assert!(loaded("any_array_methods.velt"));
    for name in ["encoded_text.velt", "hex_encode.velt", "base64_encode.velt"] {
        assert!(!loaded(name), "{name} loaded for a number array");
    }
}

/// A database client with typed rows declares generated functions, which a program that only
/// connects never uses: it loaded `Proxy`'s modules and every other such global, whose code its
/// binary then had.
#[test]
fn a_generated_function_loads_no_global_nothing_mentions() {
    let dir = test_dir::TestDir::new();
    let generator = "import { InstanceRequest, Output } from \"velt/generate\";\n\
        export function size(req: InstanceRequest, out: Output): void {\n  \
        out.line(`return 3;`);\n}\n";
    std::fs::write(dir.path().join("gen.velt"), generator).unwrap();
    let rest = "export function sized<T>(): i64 {\n  return size<T>();\n}\nconsole.log(\"a\");\n";
    let plain = std_lines(
        dir.path(),
        &format!("function size<T>(): i64 {{\n  return 3;\n}}\n{rest}"),
    );
    let generated = std_lines(
        dir.path(),
        &format!("declare generated(\"./gen\") function size<T>(): i64;\n{rest}"),
    );
    assert_eq!(generated, plain);
}

/// The generator's code uses methods no source file of the program mentions, not even the
/// generator's own: they are loaded for it, in the first build, in one that starts from the code
/// the first cached, and in a check by units that makes std's unit and one that reads it; also where
/// none is kept, with no directory for it or for a program that adds to std (#7445).
#[test]
fn generated_code_has_the_globals_it_mentions() {
    let dir = test_dir::TestDir::new();
    let generator = r#"import { InstanceRequest, Output } from "velt/generate";
export function show(req: InstanceRequest, out: Output): void {
  const x = req.params[0];
  out.line(`const t: [number, number] = [${x}, 2];`);
  out.line(`const m = t.${"ma" + "p"}((v) => v * 2);`);
  out.line(`return ${x}.${"to" + "Fixed"}(2) + " " + Math.${"cb" + "rt"}(27) + " " + m.length;`);
}
"#;
    std::fs::write(dir.path().join("gen.velt"), generator).unwrap();
    let main = "declare generated(\"./gen\") function show<T>(x: number): string;\n\
        console.log(show<i64>(1.5));\n";
    std::fs::write(dir.path().join("main.velt"), main).unwrap();
    let units = [("VELT_UNITS", "2"), ("VELT_UNITS_MAKE", "1")];
    for envs in [&[][..], &[], &units, &units] {
        assert_eq!(velt(dir.path(), &["run"], envs).0, "1.50 3 2\n", "{envs:?}");
    }
    let namespace =
        "declare global {\n  namespace Mine {\n    interface Env { a: string }\n  }\n}\n";
    let adds = "declare module \"velt/net/http\" {\n  interface Cookie { mine?: number; }\n}\n";
    for (before, nowhere) in [
        ("", true),
        (namespace, true),
        (namespace, false),
        (adds, false),
    ] {
        std::fs::write(dir.path().join("main.velt"), format!("{before}{main}")).unwrap();
        let mut cmd = command(dir.path(), &["run"], &units);
        if nowhere {
            cmd.env_remove("VELT_UNITS_DISK")
                .env("VELT_BUILD_CACHE", "off");
        }
        assert_eq!(output(cmd).0, "1.50 3 2\n", "{nowhere} {before}");
    }
}

/// It names globals no module of the program does, as if it were part of the module that declares
/// the function: `JSON`, a regular expression, `URL`; a name that module binds itself is its own.
#[test]
fn generated_code_names_globals_of_its_own() {
    let dir = test_dir::TestDir::new();
    let generator = r#"import { InstanceRequest, Output } from "velt/generate";
export function show(req: InstanceRequest, out: Output): void {
  const x = req.params[0];
  out.line(`const u = new URL("http://h/p");`);
  out.line(`return JSON.stringify([${x}]) + /b+/.test("abc") + u.pathname + new Response().own;`);
}
"#;
    std::fs::write(dir.path().join("gen.velt"), generator).unwrap();
    let main = "declare generated(\"./gen\") function show<T>(x: number): string throws Error;\n\
        class Response {\n  own: string = \"mine\";\n}\n\
        console.log(show<i64>(1.5));\n";
    std::fs::write(dir.path().join("main.velt"), main).unwrap();
    for _ in 0..2 {
        assert_eq!(velt(dir.path(), &["run"], &[]).0, "[1.5]true/pmine\n");
    }
}
