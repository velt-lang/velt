//! Loops over an array that may be a view (velt_vir `view_unswitch`), in a program with a view of that type:
//! the copy for a plain array goes on in the original by the loop's head, so no loop has two ways in, which
//! would keep the optimizer from every loop of the function; and what a view needs stands outside
//! the function, by one call.

mod no_window;

use std::collections::{HashMap, HashSet};

const PROGRAM: &str = r#"
import { f32x4 } from "velt/simd";
class Mesh {
  places: f32[] = [];
  at: u32[] = [];
  sum(rows: usize): f32 {
    let sum: f32 = 0;
    for (let r: usize = 0; r < rows; r += 1) {
      for (let i: usize = 0; i < this.at.length; i += 1) {
        const p = this.at[i] as usize;
        sum += this.places[p] * this.places[p + 1];
        this.places[p] = sum;
      }
      sum += this.places[r];
    }
    return sum;
  }
  load(): f32 {
    let sum = f32x4.splat(0);
    for (let i: usize = 0; i < this.places.length; i += 4) {
      sum = sum.add(f32x4.loadPartial(this.places, i));
    }
    return sum.sum();
  }
}
const mesh = new Mesh();
for (let i = 0; i < 8; i++) {
  mesh.places.push(i as f32);
  mesh.at.push((i % 3) as u32);
}
console.log(mesh.sum(2), mesh.load());
const held: any = [1.5, 2.5];
console.log((held as f32[])[1]);
"#;

/// A block's statements, and where it goes.
type Blocks = HashMap<String, (Vec<String>, Vec<String>)>;

/// The functions of `vir` by their first lines.
fn functions(vir: &str) -> Vec<(String, Blocks)> {
    let mut out: Vec<(String, Blocks)> = vec![];
    let mut at = String::new();
    for l in vir.lines() {
        if l.starts_with("fn#") {
            out.push((l.to_string(), Blocks::new()));
            continue;
        }
        let Some((_, blocks)) = out.last_mut() else {
            continue;
        };
        let t = l.trim();
        if let Some(b) = t.strip_suffix(':').filter(|b| b.starts_with("bb")) {
            at = b.to_string();
            blocks.insert(at.clone(), Default::default());
        } else if let Some((stmts, to)) = blocks.get_mut(&at) {
            stmts.push(t.to_string());
            // The last line of a block says where it goes.
            let words = t.split(|c: char| !c.is_alphanumeric());
            let blocks = words.filter(|w| {
                (w.strip_prefix("bb")).is_some_and(|n| !n.is_empty() && n.parse::<u32>().is_ok())
            });
            let next: Vec<String> = blocks.map(str::to_string).collect();
            if !next.is_empty() {
                *to = next;
            }
        }
    }
    out
}

/// Whether every loop has one way in: taking away the edges to a block that dominates their source
/// leaves no way round.
fn one_way_in(blocks: &Blocks) -> bool {
    let reach = |without: Option<&str>| {
        let mut seen = HashSet::new();
        let mut work = vec!["bb0".to_string()];
        while let Some(b) = work.pop() {
            if Some(b.as_str()) != without && seen.insert(b.clone()) {
                work.extend(blocks[&b].1.iter().cloned());
            }
        }
        seen
    };
    let all = reach(None);
    // Per block, those that every way to them passes it.
    let under: HashMap<&String, HashSet<String>> =
        (all.iter()).map(|b| (b, &all - &reach(Some(b)))).collect();
    let mut left: HashSet<&String> = all.iter().collect();
    loop {
        let done: Vec<&String> = (left.iter().copied())
            .filter(|b| {
                let forward = |to: &&String| !under[*to].contains(*b);
                !(blocks[*b].1.iter().filter(forward)).any(|to| left.contains(to))
            })
            .collect();
        if done.is_empty() {
            return left.is_empty();
        }
        done.iter().for_each(|b| _ = left.remove(*b));
    }
}

#[test]
fn a_loop_over_an_array_that_may_be_a_view_has_one_way_in() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.velt"), PROGRAM).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "--emit=vir", "main.velt"])
        .current_dir(dir.path());
    let out = cmd.output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let vir = String::from_utf8(out.stdout).unwrap();
    let all = functions(&vir);
    let method = |name: &str| {
        let found = all.iter().find(|(f, _)| f.contains(name));
        &found.unwrap_or_else(|| panic!("no {name}")).1
    };
    for name in ["_V4MeshM3sum(", "_V4MeshM4load("] {
        let blocks = method(name);
        assert!(one_way_in(blocks), "{name} has a loop with two ways in");
        let text: Vec<&String> = blocks.values().flat_map(|b| &b.0).collect();
        assert!(
            text.iter()
                .any(|s| s.contains("viewelem") || s.contains("viewlen")),
            "{name} asks for no view: the program has none of this type any more"
        );
        // The original is entered by a number.
        assert!(name.contains("load") || text.iter().any(|s| s.starts_with("switch")));
    }
    let load = method("f32x4M11loadPartial");
    let inline = |s: &&String| s.contains("arrayView");
    assert_eq!(load.values().flat_map(|b| &b.0).filter(inline).count(), 0);
}
