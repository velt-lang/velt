//! What the functions of programs asked while they were lowered, and the code they got: whether two
//! that asked the same have the same (`tests/asked.rs`, `tests/asked_names.rs`).

use std::collections::HashMap;
use std::path::Path;

/// `(symbol, print of the questions)` to the prints of its code, each with a program that has it.
pub type Codes = HashMap<(String, String), HashMap<String, String>>;

/// Lowers `file` and adds its functions to `codes`: how many were there with the same answers,
/// `None` when it doesn't build (a golden of another target, or one refused).
/// `drop`: a question left out (`VELT_ASKED_DROP`).
pub fn add(file: &Path, dir: &Path, drop: Option<&str>, codes: &mut Codes) -> Option<usize> {
    let name = file.file_stem().unwrap().to_string_lossy().into_owned();
    let asked = dir.join("asked");
    let mut c = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    // From its folder, whose path is in nothing then.
    c.arg("build")
        .arg(file.file_name().unwrap())
        .current_dir(file.parent().unwrap())
        .args(["--emit", "vir"])
        .env("VELT_HOME", dir.join("home"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_ASKED", &asked)
        .env("VELT_ASKED_NAME", &name)
        // The code that is kept is what the debug optimizer leaves.
        .env("VELT_ASKED_OPTIMIZED", "1")
        .env_remove("VELT_ASKED_DROP");
    if let Some(what) = drop {
        c.env("VELT_ASKED_DROP", what);
    }
    let out = c.output().unwrap();
    let Ok(lines) = std::fs::read_to_string(asked.join(format!("{name}.asked"))) else {
        assert!(!out.status.success(), "{name}: built and wrote nothing");
        return None;
    };
    let mut again = 0;
    for line in lines.lines() {
        let [symbol, own, code, asked, told] = line.split(' ').collect::<Vec<_>>()[..] else {
            panic!("{name}: a line of another form: {line}");
        };
        // A pass before the last only finds the counted types, by what functions tell.
        let symbol = match code {
            "-" => format!("{symbol}'"),
            _ => symbol.to_string(),
        };
        if own != "-" {
            continue;
        }
        let known = codes.entry((symbol, asked.into())).or_default();
        again += usize::from(!known.is_empty());
        known
            .entry(format!("{code} {told}"))
            .or_insert_with(|| name.clone());
    }
    Some(again)
}

/// The functions with more than one code for the same answers, with two programs.
pub fn wrong(codes: &Codes) -> Vec<String> {
    let mut out: Vec<String> = (codes.iter())
        .filter(|(_, c)| c.len() > 1)
        .map(|((symbol, _), c)| {
            let mut programs: Vec<&str> = c.values().map(String::as_str).collect();
            programs.sort_unstable();
            format!("{symbol} differs between {}", programs[..2].join(" and "))
        })
        .collect();
    out.sort();
    out
}
