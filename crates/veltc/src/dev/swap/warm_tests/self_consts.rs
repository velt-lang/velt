//! Edits of constants that use themselves and each other, and of what their types hang on. Each version is
//! compared with a cold build, as every reload of a `Differential` is.

use super::differential::{Differential, Reload};

const SRC: &str = "class Own { n = 3; f() { return this.n + 1; } }
function owned(s: (n: number, own: Own | null) => () => number): (n: number, own: Own | null) => number {
  return (n, o) => s(n, o)();
}
const Tree = owned((n, own) => () => n === 0 ? Number(own?.f() ?? 0) : Tree(n - 1, own) + Even(0, own));
const Even = owned((n, own) => () => n === 0 ? 1 : Odd(n - 1, own));
const Odd = owned((n, own) => () => n === 0 ? 0 : Odd(n - 2, own) + Even(n - 1, own));
const made = mid(3);
function mid(k: number): number { return k + 1; }
function main() { console.log(Tree(mid(1), new Own()), Even(3, null), made); }
";

#[test]
fn edits_of_constants_that_use_themselves_give_what_a_cold_build_gives() {
    for (from, to, warm) in [
        ("return this.n + 1;", "return this.n + 2;", true),
        ("return this.n + 1;", "return `${this.n}`;", false),
        ("Tree(n - 1, own)", "Tree(n - 1, null)", true),
        ("? 1 : Odd(n - 1, own)", "? 1 : Even(n - 1, own)", true),
        ("? 0 : Odd(n - 2, own)", "? 0 : Tree(n - 1, own)", true),
    ] {
        let edited = SRC.replacen(from, to, 1);
        assert_ne!(edited, SRC, "{from}");
        let mut d = Differential::start(&[("main.velt", SRC)]).expect("it builds");
        for text in [edited.as_str(), SRC, &edited] {
            let out = d.reload(&[("main.velt", text)]);
            assert_eq!(matches!(out, Reload::Warm), warm, "{to}: {out:?}");
        }
    }
}
