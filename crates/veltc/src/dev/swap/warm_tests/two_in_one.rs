//! Files in which one statement declares several variables (`const A = 1, B = 2;`), which the parser makes an
//! item of each (`edits.rs`).

use super::differential::{Differential, Reload};

const LIB: &str = "export const K = 6;
export const NAME = \"n\";
export function made(n: number): number[] { return [n]; }
";

/// What the file of each program names a constant of another file by stays no copy of it, and an edit in such a
/// file is taken as one elsewhere is.
#[test]
fn an_edited_constant_reaches_a_file_with_two_in_one_statement() {
    let each = |(declared, shown): (&str, &str)| {
        let src = format!(
            "import {{ K, NAME, made }} from \"./lib\";
{declared}
function view(): string {{ return `${{K}} ${{NAME}} ${{{shown}}} ${{made(2)[0]}}`; }}
function main() {{ console.log(view()); }}
"
        );
        let files = [("main.velt", &*src), ("lib.velt", LIB)];
        let mut d = Differential::start(&files).expect("the program builds");
        for (from, to) in [("K = 6", "K = 7"), ("\"n\"", "\"other\"")] {
            let out = d.reload(&[("lib.velt", &LIB.replace(from, to))]);
            assert!(matches!(out, Reload::Warm), "{declared}, {to}: {out:?}");
        }
        for (from, to) in [("made(2)", "made(3)"), ("2;", "4;")] {
            let edited = src.replacen(from, to, 1);
            assert_ne!(edited, src, "{declared}: {from}");
            let out = d.reload(&[("main.velt", &edited)]);
            assert!(matches!(out, Reload::Warm), "{declared}, {to}: {out:?}");
        }
    };
    std::thread::scope(|s| {
        for half in [
            &[
                ("const A = 1, B = 2;", "A + B"),
                ("export const A = K, B = 2;", "A + B"),
                ("const A = 1, B = K * 2;", "A + B"),
            ][..],
            &[
                ("const A = made(K), B = A[0] + 2;", "B"),
                (
                    "const f = () => K, g = (n: number) => { return n + 2; };",
                    "f() + g(1)",
                ),
                ("let a = K, b: number = 2;", "a + b"),
            ],
        ] {
            s.spawn(move || half.iter().copied().for_each(each));
        }
    });
}
