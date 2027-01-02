//! A save can replace the callee of an older stack frame (#7979). Its arguments
//! need not be among the ones in the new source.
mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use reload_support::{Dev, Mark};
use std::io::Write;

const SCORE: &str = r#"export function score(n: number): number {
  if (n < 0) return 101;
  if (n === 0) return 102;
  let sum = 0;
  for (let i = 0; i < n; i++) sum += i & 255;
  return sum;
}
"#;

fn waiting(warm: &str, saves: &[i32], next: &str) {
    with_callee(warm, saves, next, |_| {
        "import { score } from \"./score\";".into()
    });
}

fn with_callee(warm: &str, saves: &[i32], next: &str, code: impl Fn(i32) -> String) {
    let dir = test_dir::TestDir::new();
    let write = |path: &str, text: &str| std::fs::write(dir.path().join(path), text).unwrap();
    write(
        "main.velt",
        r#"import { call } from "./call";
setInterval(() => { call(); }, 50);
"#,
    );
    write("score.velt", SCORE);
    let caller = |n: i32| {
        let score = code(n);
        write(
            "call.velt",
            &format!(
                r#"import {{ readLineSync }} from "velt/process";
{score}
export function call(): void {{
  console.log("entered");
  readLineSync();
  console.log("answer", score({n}));
}}
"#
            ),
        )
    };
    caller(-1);
    let (dev, mut input) = Dev::waiting(
        dir.path(),
        &[("VELT_DEV_WARM", warm), ("VELT_DEV_VERIFY", "1")],
    );
    dev.wait_stdout(Mark::default(), "entered").unwrap();
    for &arg in saves {
        let mark = dev.mark();
        caller(arg);
        dev.wait_stderr_any(
            mark,
            &[
                "velt dev: hot-swapped",
                "velt dev: restarted",
                "velt dev: build failed",
            ],
        )
        .unwrap();
        let log = dev.stderr_since(mark).join("\n");
        assert!(
            log.contains("velt dev: hot-swapped") && !log.contains("not the cold one"),
            "{log}"
        );
    }
    let mark = dev.mark();
    writeln!(input, "go").unwrap();
    assert_eq!(dev.stdout_line(mark, "answer ").unwrap(), "answer 101");
    dev.wait_stdout(mark, "entered").unwrap();
    let mark = dev.mark();
    writeln!(input, "go").unwrap();
    assert_eq!(dev.stdout_line(mark, "answer ").unwrap(), next);
}

#[test]
fn an_old_caller_can_still_pass_a_negative_number() {
    waiting("1", &[4], "answer 6");
}

#[test]
fn two_saves_before_the_old_caller_resumes() {
    waiting("1", &[4, 5], "answer 10");
}

#[test]
fn a_reverted_save_keeps_the_earlier_arguments() {
    waiting("1", &[4, -1], "answer 101");
}

#[test]
fn a_cold_reload_also_accepts_the_old_argument() {
    waiting("off", &[4], "answer 6");
}

/// Both score and inner take -1 before the first save, then positive
/// arguments. The waiting caller resumes with -1 after both saves.
fn pair(n: i32, through_new: bool) -> String {
    let (bridge, call) = if through_new && n >= 0 {
        (
            format!("function bridge(): number {{ return inner({n}); }}"),
            "bridge()".to_owned(),
        )
    } else {
        (String::new(), format!("inner({n})"))
    };
    let outer = SCORE.replace("return sum;", &format!("return sum + {call};"));
    let inner = SCORE
        .replace("score", "inner")
        .replace("return sum;", &format!("return sum + {n};"));
    format!("{inner}\n{bridge}\n{outer}")
}

#[test]
fn two_widened_functions_and_a_waiting_caller() {
    with_callee("1", &[4, 5], "answer 25", |n| pair(n, false));
}

#[test]
fn a_new_helper_reaches_the_other_widened_function() {
    with_callee("1", &[4, 5], "answer 25", |n| pair(n, true));
}
