//! A cast of an `any` to a generator type takes every generator of its values as it is
//! (velt_vir any_generator.rs). The type it gives has an `any` table only where the program holds an
//! object of that very type as `any`: made for the cast's test alone, it would keep the glue of every
//! member of the type in the program.

mod no_window;
mod test_dir;

/// `velt build --emit vir` of `src`.
fn vir(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The hash glue, an entry of every `any` table, of a `class` that gives numbers.
fn table_glue(vir: &str, class: &str) -> Vec<String> {
    vir.lines()
        .filter(|l| l.starts_with("fn#") && l.contains("_Ganyhash_"))
        .filter(|l| {
            l.contains(&format!(
                "{class}_3cf64_2c_20std_2fprelude_2ferrors_3a_3aError"
            ))
        })
        .map(str::to_string)
        .collect()
}

#[test]
fn a_cast_makes_no_table_of_the_type_it_gives() {
    let sync = vir(
        "function* names(n: number): Generator<string> { for (let i = 0; i < n; i++) yield \"a\"; }\n\
         const held: any[] = [names(3)];\n\
         let t = 0;\n\
         for (const a of held) { for (const x of a as Generator<number>) t += x; }\n\
         console.log(t);\n",
    );
    assert_eq!(table_glue(&sync, "_3aGenerator"), Vec::<String>::new());
    let asynchronous = vir(
        "async function* names(n: number): AsyncGenerator<string> { for (let i = 0; i < n; i++) yield \"a\"; }\n\
         const held: any[] = [names(3)];\n\
         let t = 0;\n\
         for (const a of held) { for await (const x of a as AsyncGenerator<number>) t += x; }\n\
         console.log(t);\n",
    );
    assert_eq!(
        table_glue(&asynchronous, "_3aAsyncGenerator"),
        Vec::<String>::new()
    );
}

#[test]
fn a_held_generator_has_its_table() {
    let out = vir(
        "const twice: any = (n: number): number => { if (n < 0) throw new RangeError(\"neg\"); return n * 2; };\n\
         function* calls(f: any): Generator<number> { yield f(1) as number; }\n\
         const a: any = calls(twice);\n\
         let t = 0;\n\
         for (const x of a as Generator<number>) t += x;\n\
         console.log(t);\n",
    );
    assert!(!table_glue(&out, "_3aGenerator").is_empty());
}
