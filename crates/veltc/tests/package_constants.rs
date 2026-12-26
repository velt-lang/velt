//! The module constants of a dependency package that nothing reads: their initializers run, as in
//! Node, and what lowering builds for them is live (velt_sema `lazy_std` `finish_kept`, #4901).

mod no_window;
mod test_dir;

/// What the package's module does, with the notes `log` has after it in Node.
const LIBS: &[(&str, &str)] = &[
    // Constants that read one kept in the module state, with defaults.
    (
        "export let changed = note(\"let\");\n\
         export const { a, b = note(\"default\") } = { a: note(\"a\") } as { a: string; b?: string };\n\
         note(\"s\");\n",
        "4 let,a,default,s\n",
    ),
    // One whose initializer calls a function of std that only it needs.
    (
        "export const { n } = { n: note(\"a\").length };\n\
         export const half = n ** 0.5;\n\
         export const shown = { half, text: `${half}` };\n",
        "1 a\n",
    ),
    // One that a function nothing calls takes over.
    (
        "export type Shape = { file: string; size: number };\n\
         const SHAPE: Shape = { file: \"x\", size: 2 ** 0.5 };\n\
         let last: Shape | null = null;\n\
         function keep(shape: Shape): string { last = shape; return shape.file; }\n\
         export function parse(src: string): string { return src + keep(SHAPE); }\n\
         note(\"s\");\n",
        "1 s\n",
    ),
];

#[test]
fn a_package_s_constants_that_nothing_reads_are_initialized() {
    let dir = test_dir::TestDir::new();
    let put = |path: &str, text: &str| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let manifest = |rest: &str| {
        format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ version: \"0.1.0\", {rest} }};\n")
    };
    put("lib/package.velt", &manifest("name: \"lib\""));
    put(
        "app/package.velt",
        &manifest("name: \"app\", dependencies: { lib: { path: \"../lib\" } }"),
    );
    put(
        "app/main.velt",
        "import { log } from \"lib\";\nconsole.log(log.length, log.join());\n",
    );
    for (lib, prints) in LIBS {
        let log = "export const log: string[] = [];\n\
                   function note(what: string): string { log.push(what); return what; }\n";
        put("lib/src/lib.velt", &format!("{log}{lib}"));
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["run", "main.velt"])
            .current_dir(dir.path().join("app"))
            .env("VELT_HOME", dir.path().join("home"))
            .env("VELT_BUILD_CACHE", "off")
            // A release compiler checks the live set too.
            .env("VELT_LIVE_CHECK", "1")
            .env_remove("VELT_UNITS")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{lib}\n{err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), *prints, "{lib}");
    }
}
