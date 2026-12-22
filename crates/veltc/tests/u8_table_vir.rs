//! A lookup by a `u8` index into a table of 256 entries runs without its bounds check in the
//! hot loop of a release build (#5200, reverse-complement's shape): the table is built by `push`
//! and then written where a write may append, so its length is not a constant LLVM knows, and
//! `range_versions` runs the loop in a copy behind one test of the length instead.
//!
//! The check: in the release VIR, some cycle of blocks does the loop's work (the `^ 90` of each
//! byte) without passing a block that branches to the lookup's panic.

mod no_window;
mod test_dir;

const PROGRAM: &str = r#"function table(): u8[] {
  const t: u8[] = [];
  for (let c = 0; c < 256; c++) {
    t.push(c as u8);
  }
  const from = "ACGT";
  for (let i = 0; i < from.length; i++) {
    const up = from.charCodeAt(i);
    t[up as usize] = (up + 32) as u8;
  }
  return t;
}

function complement(buf: u8[], map: u8[]): void {
  for (let i: usize = 0; i < buf.length; i++) {
    buf[i] = map[buf[i] as usize] ^ 90;
  }
}

function main(): void {
  const map = table();
  const buf: u8[] = [];
  for (let i = 0; i < 1000; i++) {
    buf.push((i * 7) as u8);
  }
  complement(buf, map);
  console.log(buf[3]);
}
"#;

/// `map[buf[i] as usize]`'s line and column in [`PROGRAM`].
const LOOKUP: &str = "main.velt:16:14\"";

fn release_vir(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--release", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The statics naming the lookup's location: its text, and the location record after it.
fn lookup_statics(vir: &str) -> Vec<String> {
    let line = (vir.lines())
        .find(|l| l.starts_with("static#") && l.ends_with(LOOKUP))
        .unwrap_or_else(|| panic!("no static ends with {LOOKUP}"));
    let n: u32 = line["static#".len()..]
        .split(' ')
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap();
    vec![format!("static#{n}"), format!("static#{}", n + 1)]
}

/// Per block of one function's VIR text: its successors, and whether it names `statics` (the
/// lookup's panic) or the loop's `^ 90`.
struct Block<'a> {
    succ: Vec<&'a str>,
    panics: bool,
    works: bool,
}

fn blocks<'a>(body: &'a str, statics: &[String]) -> std::collections::HashMap<&'a str, Block<'a>> {
    let mut blocks = std::collections::HashMap::new();
    let mut current = None;
    for line in body.lines() {
        let t = line.trim();
        if let Some(label) = t.strip_suffix(':').filter(|l| l.starts_with("bb")) {
            current = Some(label);
            blocks.insert(
                label,
                Block {
                    succ: vec![],
                    panics: false,
                    works: false,
                },
            );
            continue;
        }
        let Some(b) = current.and_then(|c| blocks.get_mut(c)) else {
            continue;
        };
        b.panics |= t
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '#'))
            .any(|w| statics.iter().any(|s| s == w));
        b.works |= t.contains("bitxor") && t.contains("90_u8");
        for word in t.split(|c: char| !c.is_ascii_alphanumeric()) {
            if word.len() > 2
                && word.starts_with("bb")
                && word[2..].bytes().all(|b| b.is_ascii_digit())
            {
                b.succ.push(word);
            }
        }
    }
    blocks
}

/// Whether a block doing the loop's work is on a cycle that passes no block branching to the
/// lookup's panic.
fn unchecked_loop(vir: &str) -> bool {
    let statics = lookup_statics(vir);
    vir.split("\nfn#").skip(1).any(|f| {
        let body = f.split("\n}").next().unwrap_or_default();
        let blocks = blocks(body, &statics);
        let checks = |b: &str| {
            blocks[b]
                .succ
                .iter()
                .any(|s| blocks.get(s).is_some_and(|t| t.panics))
        };
        let next = |b: &str| -> Vec<&str> {
            blocks[b]
                .succ
                .iter()
                .copied()
                .filter(|s| blocks.contains_key(s) && !checks(s))
                .collect()
        };
        blocks
            .iter()
            .filter(|(l, b)| b.works && !checks(l))
            .any(|(start, _)| {
                let mut seen = std::collections::HashSet::new();
                let mut work = next(start);
                while let Some(b) = work.pop() {
                    if b == *start {
                        return true;
                    }
                    if seen.insert(b) {
                        work.extend(next(b));
                    }
                }
                false
            })
    })
}

#[test]
fn a_u8_lookup_into_a_table_of_256_runs_without_its_check() {
    let vir = release_vir(PROGRAM);
    assert!(
        unchecked_loop(&vir),
        "every loop doing the lookups checks the index:\n{vir}"
    );
}
