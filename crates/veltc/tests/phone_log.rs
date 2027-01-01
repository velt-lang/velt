//! What a program prints on a phone goes to the system's log (std/lang/hooks/log_lines.velt), a line
//! an entry. No phone here: on Linux a copy of std takes the log's files too, with an entry written to
//! descriptor 3 in the place of Android's log.

#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};

use no_window::command;

mod no_window;
mod std_copy;
mod test_dir;

/// An entry: the stream, the text, and a mark for its end.
const WRITE: &str = r#"
declare c("c") function dprintf$log(fd: i32, format: Ptr<u8> | null, ...args: CVarArgs): i32;

export function writeEntry(fd: i32, text: usize): void {
  const format = "%d %s|\n\0";
  // SAFETY: a format for the number and the C string that follow it.
  unsafe {
    dprintf$log(3, Ptr.orNull<u8>(strDataAddress(format)), fd, Ptr.orNull<u8>(text));
  }
}
"#;

const PRINTS: &str = r#"
console.log("one");
console.log("two\nlines");
console.log("");
console.log("a\0b");
console.log("é".repeat(2100) + "end");
console.log("x" + "é".repeat(2100) + "end");
console.log("y".repeat(4000));
console.error("an error");
process.stderr.write("an unfinished error");
process.stdout.write("no end");
process.stdout.write(" of line");
await sleep(1);
throw new Error("nobody caught it");
"#;

/// std with the log's files on Linux.
fn std_with_log(dir: &Path) -> PathBuf {
    let std = std_copy::with_probe(dir, "");
    let replace = |file: &str, old: &str, new: &str| {
        let path = std.join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches(old).count(), 1, "{file}: `{old}`");
        std::fs::write(&path, text.replace(old, new)).unwrap();
    };
    let none = r#"default: "./lang/hooks/log_none.velt""#;
    replace("imports.velt", none, &none.replace("none", "lines"));
    let android = r#"android: "./lang/hooks/log_android.velt" }"#;
    let here = android.replace(" }", r#", linux: "./lang/hooks/log_android.velt" }"#);
    replace("imports.velt", android, &here);
    let path = std.join("lang/hooks/log_android.velt");
    let text = std::fs::read_to_string(&path).unwrap();
    let (reads, _) = text.split_once("/** Writes the C string").unwrap();
    let import = "import { CVarArgs } from \"velt/ffi/c_var_args\";\n";
    let (about, rest) = reads.split_at(reads.find("import ").unwrap());
    std::fs::write(&path, format!("{about}{import}{rest}{WRITE}")).unwrap();
    std
}

#[test]
fn what_leads_nowhere_goes_to_the_log_a_line_an_entry() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let std = std_with_log(dir);
    std::fs::write(dir.join("prints.velt"), PRINTS).unwrap();
    for release in [&[][..], &["--release"]] {
        let o = command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "prints.velt", "-o", "prints"])
            .args(release)
            .current_dir(dir)
            .env("VELT_STD", &std)
            .env("VELT_HOME", dir.join("home"))
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let run = |to: &str| {
            let o = command("sh")
                .args(["-c", &format!("./prints {to} 3>log")])
                .current_dir(dir)
                .output()
                .unwrap();
            assert_eq!(o.status.code(), Some(1), "{o:?}");
            let log = std::fs::read(dir.join("log")).unwrap();
            let log = String::from_utf8(log).expect("no character is cut in two");
            (log, String::from_utf8(o.stdout).unwrap())
        };

        let (log, _) = run(">/dev/null 2>/dev/null");
        let of = |fd: &str| -> Vec<String> {
            let entries = log.split("|\n").filter_map(|e| e.strip_prefix(fd));
            entries.map(str::to_string).collect()
        };
        let e = |n: usize| "é".repeat(n);
        let told = [
            "one".to_string(),
            "two".into(),
            "lines".into(),
            String::new(),
            "a b".into(),
            // At most 4,000 bytes to an entry, which end before the character the last of them is of.
            e(1999),
            e(101) + "end",
            format!("x{}", e(1999)),
            e(101) + "end",
            "y".repeat(4000),
            // The program ends with it.
            "no end of line".into(),
        ];
        assert!(of("1 ") == told, "{release:?}: {:?}", of("1 "));
        let errors = of("2 ").join("\n");
        assert!(
            errors.starts_with("an error\nan unfinished errorUncaught "),
            "{errors}"
        );
        assert!(errors.contains("nobody caught it"), "{errors}");

        // A stream that leads somewhere is no matter of the log's.
        let (log, out) = run("2>/dev/null");
        assert!(out.starts_with("one\ntwo\nlines\n\na\0b\n"), "{out:?}");
        assert!(log.starts_with("2 an error|\n"), "{log}");
    }
}

/// The iPhone's log shows nothing of an entry whose format lies among a debug build's constants.
#[test]
fn the_iphone_s_format_is_no_constant() {
    let dir = test_dir::TestDir::new();
    let file = dir.path().join("hello.velt");
    std::fs::write(&file, "console.log(\"hello\");\n").unwrap();
    let o = command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--emit", "vir", "--target"])
        .arg("aarch64-apple-ios-sim")
        .arg(&file)
        .env("VELT_HOME", dir.path().join("home"))
        .output()
        .unwrap();
    let vir = String::from_utf8_lossy(&o.stdout);
    assert!(
        o.status.success() && vir.contains(" syslog("),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let constants = vir.lines().filter(|l| l.starts_with("static#"));
    let formats: Vec<_> = constants.filter(|l| l.contains("\"%s")).collect();
    assert!(formats.is_empty(), "{formats:?}");
}
