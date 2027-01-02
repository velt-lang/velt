//! Only a program that runs something on the executor in Velt has it
//! (#2649 P3(a), velt_sema `lazy_std` `sched_hooks`): async code anywhere it reaches (also through
//! a function value, or inside std behind a synchronous API), or an extern the executor serves
//! (timers, microtasks, `new Promise`'s latch). A program without such code is built as without
//! the variable: no executor, and its module state through the runtime's entries. Each program
//! must print what Node prints.

use std::path::Path;

use executor_ways::{Way, WAYS};
use no_window::command;

mod executor_ways;
mod no_window;
mod test_dir;

/// `src` built with the executor `way` and run: its stdout, and its binary. With the executor
/// compiled in, so is all of std's code it needs: std's prebuilt objects, in a warmed build cache,
/// bring more functions than the program reaches, whose names [`check`] would find.
fn build_and_run(dir: &Path, name: &str, src: &str, way: Way) -> (String, Vec<u8>) {
    let file = dir.join(format!("{name}.velt"));
    std::fs::write(&file, src).unwrap();
    let exe = dir.join(format!(
        "{name}_std{}",
        if cfg!(windows) { ".exe" } else { "" }
    ));
    let mut velt = command(env!("CARGO_BIN_EXE_velt"));
    velt.arg("build").arg(&file).arg("-o").arg(&exe);
    way.set(&mut velt);
    if way == Way::CompiledIn {
        velt.env("VELT_STD_OBJECT", "0");
    }
    let o = velt.current_dir(dir).output().unwrap();
    assert!(
        o.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    let o = command(&exe).env("VELT_THREADS", "1").output().unwrap();
    assert_eq!(
        o.status.code(),
        Some(0),
        "{name}: {}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    let out = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
    (out, std::fs::read(&exe).unwrap())
}

/// Builds `src`: it prints `want`, and has the executor in Velt exactly when `executor` (and its module lock when `module_lock`).
fn check(name: &str, src: &str, want: &str, executor: bool, module_lock: bool) {
    // The executor in Velt waits in an epoll or kqueue reactor; Windows has none yet.
    if !cfg!(unix) {
        return;
    }
    let dir = test_dir::TestDir::new();
    for way in WAYS {
        let (std, std_bin) = build_and_run(dir.path(), name, src, way);
        assert_eq!(std, want, "{name} ({way:?})");
        assert_eq!(
            way.has(&std_bin, "schedBlockOn"),
            Some(executor),
            "{name} ({way:?}): the executor in Velt is in the std build"
        );
        assert_eq!(
            way.has(&std_bin, "schedModuleState"),
            Some(module_lock),
            "{name} ({way:?}): module state through the executor's lock"
        );
    }
}

#[test]
fn a_program_without_tasks_has_no_executor() {
    let src = "function main() {\n  console.log(\"hello\");\n}\n";
    check("plain", src, "hello\n", false, false);
}

#[test]
fn module_state_without_tasks_goes_through_the_runtime() {
    let src = "let count = 0;\nfunction bump(): number {\n  count += 1;\n  return count;\n}\n\
               function main() {\n  bump();\n  console.log(bump(), count);\n}\n";
    check("state", src, "2 2\n", false, false);
}

#[test]
fn a_synchronous_api_that_starts_promises_runs_on_the_executor() {
    // `main` is synchronous and awaits nothing; std's promise and timer code behind it does run
    // on the executor (microtasks, a timer).
    let src = "function main() {\n  Promise.resolve(1).then((v) => console.log(\"then\", v));\n  \
               setTimeout(() => console.log(\"timer\"), 1);\n  console.log(\"main\");\n}\n";
    check("sync_api", src, "main\nthen 1\ntimer\n", true, false);
}

#[test]
fn async_code_reached_only_through_a_function_value_runs_on_the_executor() {
    let src = "async function hidden(): Promise<string> {\n  return \"via a value\";\n}\n\
               function pick(): () => Promise<string> {\n  return hidden;\n}\n\
               function main() {\n  const f = pick();\n  f().then((s) => console.log(s));\n}\n";
    check("fn_value", src, "via a value\n", true, false);
}

#[test]
fn module_state_with_tasks_takes_the_executors_lock() {
    let src = "let count = 0;\nasync function add(n: number): Promise<number> {\n  await null;\n  \
               count += n;\n  return count;\n}\nasync function main() {\n  console.log(await add(2));\n}\n";
    check("state_tasks", src, "2\n", true, true);
}

/// The VIR of `files` (name, source; the first is the root).
fn vir_of(files: &[(&str, &str)]) -> String {
    vir_with(files, &[])
}

/// [`vir_of`] with the variables `env` set.
fn vir_with(files: &[(&str, &str)], env: &[(&str, &str)]) -> String {
    let dir = test_dir::TestDir::new();
    for (name, src) in files {
        std::fs::write(dir.path().join(name), src).unwrap();
    }
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", files[0].0, "--emit", "vir"])
        .current_dir(dir.path())
        .env_remove("VELT_EAGER_STD")
        .env_remove("VELT_CHECK_ALL_STD")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{env:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// A module initializer that arms a timer puts the program on the executor: every access of
/// module state then goes through the executor's module lock (its three hooks), none through the
/// runtime's entries, though `main` itself runs nothing on it. Without the variable, module state
/// is reached as before the executor in Velt, with no access functions in between.
#[test]
fn module_state_takes_one_path_decided_after_the_initializers() {
    let dep = "export let count = 0;\nfunction arm(): number {\n  setTimeout(() => {\n    count += 1;\n  }, 1);\n  return 2;\n}\nexport const armed = arm();\n";
    let main = "import { count, armed } from \"./dep\";\nlet local = 1;\nfunction main() {\n  local += armed;\n  console.log(\"main\", local, count);\n}\n";
    let files = [("main.velt", main), ("dep.velt", dep)];
    let std = vir_of(&files);
    for hook in ["schedModuleState", "schedModuleBlock", "schedModuleReady"] {
        assert!(
            std.contains(hook),
            "the executor's {hook} is not used:\n{std}"
        );
    }
    let runtime = |vir: &str| {
        let helpers = vir.split("\nfn#").filter(|f| f.contains("_Gmodule_"));
        helpers.filter(|f| f.contains("velt_module_")).count()
    };
    assert_eq!(
        runtime(&std),
        0,
        "an access function calls the runtime's entry"
    );
}

/// The module-state path is decided once `velt_main` is built, not while `build_main` builds what
/// it queued (#2880's review). Here `main` touches no module state, so the module initializers
/// are first lowered in `build_main` (`init_module_state`), and only they reach `read`, which
/// reads module state and then calls `arm`, which arms the program's only timer. Built as
/// `build_main`'s queue empties, `read`'s access came before `arm` and took the runtime's entry,
/// and the timer's code the executor's.
#[test]
fn state_read_by_code_only_an_initializer_reaches_takes_one_path() {
    let dep = "export let count = 1;\nfunction arm() {\n  \
               setTimeout(() => console.log(\"timer\"), 1);\n}\n\
               function read(): number {\n  const c = count++;\n  arm();\n  return c;\n}\n\
               export const total = read();\n";
    let main = "import \"./dep\";\nfunction main() {\n  console.log(\"main\");\n}\n";
    let std = vir_of(&[("main.velt", main), ("dep.velt", dep)]);
    assert!(
        std.contains("schedModuleState"),
        "the executor's lock is not used:\n{std}"
    );
    let helpers = std.split("\nfn#").filter(|f| f.contains("_Gmodule_"));
    let runtime: Vec<&str> = helpers.filter(|f| f.contains("velt_module_")).collect();
    assert!(
        runtime.is_empty(),
        "an access calls the runtime's entry:\n{}",
        runtime.join("\nfn#")
    );
}

/// Constants whose references are counted without atomics keep the lock: two tasks that take one out
/// at once would lose counts. The type decides, at any depth: a list, an object that holds one, a map,
/// `any`, and a union with a list in it. Beside them a text, which needs no lock.
#[test]
fn a_constant_with_plain_counts_is_read_with_the_lock() {
    let taken = |name: &str, init: &str, ty: &str| {
        let main = format!(
            "function made(): {ty} {{ return {init}; }}\nconst held: {ty} = made();\n\
             async function take(): Promise<{ty}> {{ await null; return held; }}\n\
             async function main() {{ const got = await spawn(take()); console.log(got !== null); }}\n"
        );
        let vir = vir_of(&[("main.velt", &main)]);
        let state = vir.contains("call fn#") && calls(&vir, "_Gmodule_state");
        (name.to_string(), state, calls(&vir, "_Gmodule_fixed"))
    };
    let lock = |name: &str| (name.to_string(), true, false);
    assert_eq!(taken("list", "[1, 2]", "number[]"), lock("list"));
    assert_eq!(
        taken("object", "{ n: [1] }", "{ n: number[] }"),
        lock("object")
    );
    assert_eq!(
        taken("map", "new Map([[\"a\", 1]])", "Map<string, number>"),
        lock("map")
    );
    assert_eq!(taken("any", "[1]", "any"), lock("any"));
    assert_eq!(taken("union", "[1]", "string | number[]"), lock("union"));
    let text = ("text".to_string(), false, true);
    assert_eq!(taken("text", "String(Date.now())", "string"), text);
}

/// An object of numbers, texts and functions is read without the lock where no code of the program can
/// write into it, and with the lock where some does, in whatever way.
#[test]
fn an_object_some_code_writes_into_is_read_with_the_lock() {
    let fixed = |write: &str| {
        let main = format!(
            "function made(): {{ n: number; f: () => number }} {{\n  \
             return {{ n: Date.now(), f: () => 7 }};\n}}\nconst held = made();\n\
             async function take(): Promise<number> {{\n  await null;\n  {write}\n  \
             return held.n + held.f();\n}}\n\
             async function main() {{\n  console.log(await spawn(take()));\n}}\n"
        );
        let vir = vir_of(&[("main.velt", &main)]);
        (
            calls(&vir, "_Gmodule_fixed"),
            calls(&vir, "schedModuleState") || calls(&vir, "_Gmodule_state"),
        )
    };
    let (free, _) = fixed("");
    assert!(free, "an object nothing writes into takes the lock");
    for write in [
        "held.n = 5;",
        "const o = held; o.n = 5;",
        "const a: any = held; a.n = 5;",
        "const a: any = held; const k = \"n\"; a[k] = 5;",
        "const a: any = held; Reflect.set(a, \"n\", 5);",
        "Object.assign(held, { n: 5 });",
        "Object.defineProperty(held, \"n\", { value: 5 });",
        "const p = new Proxy(held, {}); p.n = 5;",
    ] {
        assert_eq!(fixed(write), (false, true), "{write}");
    }
}

/// Does a function of the program's own file call the access function `name`?
fn calls(vir: &str, name: &str) -> bool {
    let mut own = vir.split("\nfn#").filter(|f| f.contains("take"));
    own.any(|f| f.lines().any(|l| l.contains("call") && l.contains(name)))
}

/// A copy of std in `dir`, for a test to change.
fn std_copy(dir: &Path) -> std::path::PathBuf {
    let std = dir.join("std");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        &std,
    );
    std
}

/// `file` built into `exe` over the std root `std`.
fn build_with_std(std: &Path, file: &Path, exe: &Path) -> std::process::Output {
    command(env!("CARGO_BIN_EXE_velt"))
        .arg("build")
        .arg(file)
        .arg("-o")
        .arg(exe)
        .current_dir(file.parent().unwrap())
        .env("VELT_STD", std)
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_BUILD_STAMP", "off")
        .output()
        .unwrap()
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let (src, dst) = (e.path(), to.join(e.file_name()));
        match e.file_type().unwrap().is_dir() {
            true => copy_tree(&src, &dst),
            false => _ = std::fs::copy(&src, &dst).unwrap(),
        }
    }
}

/// A program that runs nothing on the executor loads none of its modules (#2882): the
/// `std-scheduler` variants of `#fs-rt`, `#process-rt`, `#net-dns` and `#child-rt` call the
/// executor's code by role (`hookCall`), and a call names it only once live code reaches it
/// (velt_sema `lazy_std/hook_stubs.rs`), not when a body is checked. So synchronous `velt/fs`,
/// `velt/process` and `execSync` programs, and one that only imports `velt/net/dns`, build and run
/// with every `lang/hooks/sched*` module gone from std, and so do one that copies promises and
/// one with the cycle collector (worker_here.velt). Importing the executor's modules instead
/// made `velt check` of such a program cost +56 % (notes-cli) to +305 % (`execSync`).
#[test]
fn programs_running_nothing_on_the_executor_load_none_of_it() {
    if !cfg!(unix) {
        return;
    }
    let dir = test_dir::TestDir::new();
    let std = std_copy(dir.path());
    let hooks = std.join("lang/hooks");
    let mut removed = 0;
    for e in std::fs::read_dir(&hooks).unwrap() {
        let name = e.unwrap().file_name().into_string().unwrap();
        if name.starts_with("sched") && name.ends_with(".velt") {
            std::fs::remove_file(hooks.join(&name)).unwrap();
            removed += 1;
        }
    }
    assert!(removed > 30, "{removed} executor modules");
    let data = dir.path().join("data.txt");
    std::fs::write(&data, "four").unwrap();
    let fs = format!(
        "import {{ existsSync, readFileSync, writeFileSync }} from \"velt/fs\";\n\
         function main() {{\n  const p = {:?};\n  writeFileSync(p + \".out\", readFileSync(p) + \"!\");\n  \
         console.log(existsSync(p), readFileSync(p + \".out\"));\n}}\n",
        data.to_str().unwrap()
    );
    let process = "import { args, cwd } from \"velt/process\";\nfunction main() {\n  \
                   console.log(args().length >= 0, cwd().length > 0);\n}\n";
    let dns = "import { lookup } from \"velt/net/dns\";\nfunction main() {\n  \
               console.log(\"no lookup\");\n}\n";
    let exec = "import { execSync } from \"velt/process/child\";\nfunction main() {\n  \
                console.log(execSync(\"echo\", [\"child\"]).stdout.trim());\n}\n";
    // A copy of a promise lowers a share: without the executor, the off-task hub's
    // (share_off.velt, #2196 J), which loads none of the executor either.
    let promises = "function copies(xs: Promise<number>[]): number {\n  const ys = xs.slice();\n  \
                    return ys.length + xs.length;\n}\nfunction main() {\n  console.log(copies([]));\n}\n";
    // A program with the cycle collector, whose owner module asks which task runs.
    let ring = "class Node {\n  next: Node | null = null;\n}\nfunction ring(): boolean {\n  \
                const a = new Node();\n  a.next = new Node();\n  a.next.next = a;\n  \
                return a.next.next === a;\n}\nfunction main() {\n  let n = 0;\n  \
                for (let i = 0; i < 5000; i++) {\n    if (ring()) n++;\n  }\n  console.log(n);\n}\n";
    let programs = [
        ("sync_fs", fs.as_str(), "true four!\n"),
        ("ring", ring, "5000\n"),
        ("sync_process", process, "true true\n"),
        ("dns_import", dns, "no lookup\n"),
        ("exec_sync", exec, "child\n"),
        ("promise_copy", promises, "0\n"),
    ];
    for (name, src, want) in programs {
        let file = dir.path().join(format!("{name}.velt"));
        std::fs::write(&file, src).unwrap();
        let exe = dir.path().join(name);
        let o = build_with_std(&std, &file, &exe);
        assert!(
            o.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        let o = command(&exe).output().unwrap();
        let out = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
        assert_eq!((o.status.code(), out.as_str()), (Some(0), want), "{name}");
    }
}

/// A hook called by role is typed from velt_common's table until live code reaches it; then its
/// own definition must have the table's signature (#2882). A pool whose `run` drifted from the
/// table (one more parameter) is an ICE naming the hook, not a call checked against the wrong
/// signature.
#[test]
fn a_hook_called_by_role_that_drifted_from_the_table_is_an_ice() {
    if !cfg!(unix) {
        return;
    }
    let dir = test_dir::TestDir::new();
    let std = std_copy(dir.path());
    let pool = std.join("lang/hooks/sched_blocking.velt");
    let text = std::fs::read_to_string(&pool).unwrap();
    let decl = "export async function run<T>(work: () => T): Promise<T> {";
    assert!(
        text.contains(decl),
        "the pool's `run` changed: update this test"
    );
    let drifted = "export async function run<T>(work: () => T, spare?: number): Promise<T> {";
    std::fs::write(&pool, text.replace(decl, drifted)).unwrap();
    let file = dir.path().join("async_fs.velt");
    let src = "import { readFile } from \"velt/fs\";\n\
               async function main() {\n  console.log((await readFile(\"missing\")).length);\n}\n";
    std::fs::write(&file, src).unwrap();
    let o = build_with_std(&std, &file, &dir.path().join("async_fs"));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success(), "built with a drifted hook");
    assert!(
        err.contains("ICE: the hook `sched_blocking_run`") && err.contains("2 parameters"),
        "{err}"
    );
}

/// Without std's modules on demand (`VELT_EAGER_STD`, `VELT_CHECK_ALL_STD`, the editor's
/// analysis), the loader loads what std calls by role up front with the executor (#2882): the
/// blocking pool, the reactor, the child processes and the resolver. Programs using `velt/fs`,
/// `velt/net/dns` and `velt/process/child` build with every std module
/// loaded, and give the VIR they give on demand (cli.md: "byte for byte the same").
#[test]
fn programs_calling_by_role_build_the_same_with_std_up_front() {
    let sync = "import { existsSync } from \"velt/fs\";\nfunction main() {\n  \
                console.log(existsSync(\"nothing here\"));\n}\n";
    let async_fs = "import { readFile } from \"velt/fs\";\nasync function main() {\n  \
                     try {\n    await readFile(\"nothing here\");\n  } catch (e) {\n    \
                     console.log(\"missing\");\n  }\n}\n";
    let dns = "import { lookup } from \"velt/net/dns\";\nasync function main() {\n  \
               console.log((await lookup(\"localhost\")).length > 0);\n}\n";
    let child = "import { exec } from \"velt/process/child\";\nasync function main() {\n  \
                 console.log((await exec(\"echo\", [\"child\"])).stdout.trim());\n}\n";
    for src in [sync, async_fs, dns, child] {
        let files = [("main.velt", src)];
        // Built whole each time: std's prebuilt objects, from a cache, are lowered apart.
        let fresh = [("VELT_BUILD_CACHE", "off"), ("VELT_BUILD_STAMP", "off")];
        let with = |var: &'static str| {
            let mut env = fresh.to_vec();
            env.push((var, "1"));
            vir_with(&files, &env)
        };
        let on_demand = vir_with(&files, &fresh);
        assert!(
            on_demand == with("VELT_EAGER_STD"),
            "std up front gives another VIR:\n{src}"
        );
        with("VELT_CHECK_ALL_STD");
    }
}

/// `velt build --target <target> --emit vir` of `src` with the variables `env` set.
fn wasm_vir_with(src: &str, target: &str, env: &[(&str, &str)]) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--target", target, "--emit", "vir"])
        .current_dir(dir.path())
        .env_remove("VELT_EAGER_STD")
        .env_remove("VELT_CHECK_ALL_STD")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{target} {env:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// Both WebAssembly targets run their tasks on the executor in Velt (#3905): with std loaded up
/// front, the executor's modules are loaded there too (velt_loader `load_up_front`), so a timer
/// program builds and lowers as on demand instead of stopping on an ICE (`schedTimerNew` with no
/// executor loaded), and builds with all of std checked.
#[test]
fn a_webassembly_timer_program_builds_the_same_with_std_up_front() {
    let src = "function main() {\n  setTimeout(() => console.log(\"t\"), 1);\n}\n";
    let fresh = [("VELT_BUILD_CACHE", "off"), ("VELT_BUILD_STAMP", "off")];
    for target in ["wasm32-wasip1", "wasm32-unknown-unknown"] {
        let with = |var: &'static str| {
            let mut env = fresh.to_vec();
            env.push((var, "1"));
            wasm_vir_with(src, target, &env)
        };
        let on_demand = wasm_vir_with(src, target, &fresh);
        assert!(
            on_demand == with("VELT_EAGER_STD"),
            "{target}: std up front gives another VIR"
        );
        // Laziness off checks all of std, so its VIR has more (as natively): it builds, on a JS
        // host with the weak core's memory from the runtime (`#weak-os`, #4478).
        with("VELT_CHECK_ALL_STD");
    }
}

/// A std root spelled through a `..` (`VELT_STD`), with std up front: the executor's WASI files,
/// whose C declarations only std may make, are std's (velt_vir `srcloc` compares a file the root
/// doesn't prefix canonically), so the timer program builds.
#[test]
fn a_wasi_build_with_a_std_root_spelled_through_dot_dot_builds() {
    let src = "function main() {\n  setTimeout(() => console.log(\"t\"), 1);\n}\n";
    let std = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("std");
    let std = std.to_string_lossy().into_owned();
    for eager in ["0", "1"] {
        let mut env = vec![
            ("VELT_BUILD_CACHE", "off"),
            ("VELT_BUILD_STAMP", "off"),
            ("VELT_STD", std.as_str()),
        ];
        if eager == "1" {
            env.push(("VELT_EAGER_STD", "1"));
        }
        wasm_vir_with(src, "wasm32-wasip1", &env);
    }
}
