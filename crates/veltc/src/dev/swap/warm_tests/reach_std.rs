//! A save whose code is the first to use something of std, and one that takes the last use away: no cold check.

use super::differential::{Differential, Reload};

const SRC: &str = "import { other } from \"./other\";
const shown: string[] = [\"a\"];
function edited(n: number, s: string): void {
  try {
    // here
  } catch (e) { shown.push(\"caught\"); }
  shown.push(s);
}
function main() {
  try { edited(3, \"b\"); } catch (e) { shown.push(\"caught\"); }
  console.log(shown.join(\" \"), other());
}
";
const OTHER: &str = "export function other(): string { return \"other\"; }\n";

/// The first use of each.
const USES: &[(&str, &str)] = &[
    ("a number printed", "const step = 5; console.log(step * n);"),
    ("a Map", "const m = new Map<string, number>(); m.set(s, n); shown.push(m.has(s) ? \"has\" : \"no\");"),
    ("a method of Map", "const m = new Map<string, number>([[s, n]]); m.forEach((v, k) => { shown.push(k); });"),
    ("a regular expression", "if (/b+/.test(s)) shown.push(s.replace(/b/g, \"c\"));"),
    ("async", "void (async () => { await sleep(1); shown.push(\"late\"); })();"),
    ("an any", "const a: any = { n, s }; shown.push(String(a.s));"),
    ("a sort", "shown.sort((a, b) => a < b ? -1 : 1);"),
    ("JSON", "shown.push(JSON.stringify({ n, s }));"),
    ("a date", "shown.push(new Date(0).toISOString());"),
];

#[test]
fn trace() {
    for (what, line) in USES {
        let mut d =
            Differential::start(&[("main.velt", SRC), ("other.velt", OTHER)]).expect("it builds");
        let with = SRC.replace("// here", line);
        for (step, text) in [
            ("first", with.as_str()),
            ("gone", SRC),
            ("again", with.as_str()),
        ] {
            let before = d.spliced;
            let out = d.reload(&[("main.velt", text)]);
            let how = match &out {
                Reload::Refused(why) => format!("COLD {why}"),
                Reload::Warm if d.spliced > before => format!("few: {}", d.again.len()),
                Reload::Warm => format!("WHOLE {:?}", d.whole),
            };
            eprintln!(
                "REACH {what} / {step}: {}",
                how.chars().take(200).collect::<String>()
            );
        }
    }
}
