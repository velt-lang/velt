//! The size of what each type held as an `any` gets for reading, writing, calling and asking for its
//! members by name (#7196; velt_vir lower/key_rows.rs, lower/slot_rest.rs). Each function compared
//! the key with every member and every name of `Object.prototype`, one call and one branch a name,
//! and had the code for a key that is no member: a third of the functions of a large application.
//! A type's names are a static table now, searched by one call, and what is the same for all types
//! is one function.

mod no_window;
mod test_dir;

/// A program that does everything to `types` object types of `fields` fields by names known when it
/// runs, in a program with proxies.
fn program(types: usize, fields: usize) -> String {
    let mut s = String::from("const p: any = new Proxy({ a: 1 }, {});\nconst all: any[] = [p];\n");
    for t in 0..types {
        let members =
            |f: &dyn Fn(usize) -> String| (0..fields).map(f).collect::<Vec<_>>().join(", ");
        let ty = members(&|i| format!("t{t}f{i}: {}", if i == 0 { "any" } else { "number" }));
        let value = members(&|i| format!("t{t}f{i}: {i}"));
        s += &format!("const v{t}: {{ {ty} }} = {{ {value} }};\nall.push(v{t});\n");
    }
    s + "try { all[1].t0f0(1); } catch (e) { console.log(\"no\"); }\nfor (const o of all) {\n  for (const k of [\"a\", \"t0f0\", \"t1f3\"]) {\n    if (k in o) { o[k] = 2; console.log(o[k]); }\n    try { o[k](1); } catch (e) { console.log(\"no\"); }\n  }\n}\n"
}

/// The functions of `src`'s VIR: their names and their lines.
fn functions(src: &str) -> Vec<(String, Vec<String>)> {
    let dir = test_dir::TestDir::new();
    let file = dir.path().join("main.velt");
    std::fs::write(&file, src).unwrap();
    let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
    c.arg("build").arg(&file).args(["--emit", "vir"]);
    c.env("VELT_HOME", dir.path().join("home"));
    let out = c.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    let mut all: Vec<(String, Vec<String>)> = vec![];
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("fn#") {
            let name = rest.split('(').next().unwrap_or("");
            let name = name.split(' ').next_back().unwrap_or("");
            all.push((name.to_string(), vec![]));
        } else if let Some((_, lines)) = all.last_mut() {
            lines.push(line.to_string());
        }
    }
    all
}

/// The lines of the `glue` functions of the types of `program`, one list a type.
fn of_types<'a>(all: &'a [(String, Vec<String>)], glue: &str) -> Vec<&'a [String]> {
    let start = format!("_G{glue}_");
    (all.iter())
        .filter(|(n, _)| n.starts_with(&start) && n.contains("_7b_20t"))
        .map(|(_, lines)| lines.as_slice())
        .collect()
}

#[test]
fn the_names_of_a_type_are_one_search() {
    let all = functions(&program(3, 12));
    for glue in ["anyget", "anyset", "anyhas"] {
        let of = of_types(&all, glue);
        assert_eq!(of.len(), 3, "{glue}");
        for lines in of {
            let calls = |f: &str| lines.iter().filter(|l| l.contains(f)).count();
            assert_eq!(calls("strAmong"), 1, "{glue}: {lines:#?}");
            assert_eq!(calls("strEquals"), 0, "{glue}: {lines:#?}");
        }
    }
}

#[test]
fn a_field_more_adds_no_code_to_a_test_of_a_name() {
    let size = |fields| {
        let all = functions(&program(2, fields));
        of_types(&all, "anyhas")[0].len()
    };
    assert_eq!(size(10), size(40));
}

#[test]
fn what_all_types_do_alike_is_one_function() {
    let all = functions(&program(6, 5));
    for glue in [
        "_Ganygetrest_",
        "_Ganysetrest_",
        "_Ganycallrest_",
        "_Ganycallheld_",
    ] {
        let n = all.iter().filter(|(n, _)| n.starts_with(glue)).count();
        assert_eq!(n, 1, "{glue}");
    }
    // A member that holds a function: no type has the code for a proxy there, or for its `this`.
    let calls = of_types(&all, "anycall");
    assert_eq!(calls.len(), 6);
    let with = |f: &str| {
        let has = |lines: &&&[String]| lines.iter().any(|l| l.contains(f));
        calls.iter().filter(has).count()
    };
    assert_eq!(with("proxyIsView"), 0);
    // One type has the member the program calls by its name.
    assert_eq!(with("_Ganycallheld_"), 1);
}

/// The names that every object has are asked for by one function of the program, and those of every array by
/// one more, whatever the types are.
#[test]
fn the_names_every_object_has_are_asked_for_once() {
    let src = program(3, 12)
        + "const lists: any[] = [[1], [\"a\"], [[true]]];\nfor (const l of lists) { console.log(\"at\" in l); }\n";
    let all = functions(&src);
    let rests = all.iter().filter(|(n, _)| n.starts_with("_Ganyhasrest_"));
    assert_eq!(rests.count(), 2);
    let of = of_types(&all, "anyhas");
    assert_eq!(of.len(), 3);
    for lines in of {
        let asks = lines.iter().filter(|l| l.contains("_Ganyhasrest_")).count();
        assert_eq!(asks, 1, "{lines:#?}");
    }
}
