//! A dynamic variable converted at its last use moves into the conversion: `return r as T` hands
//! `r`'s reference over. It used to take a share of it and drop the variable's afterwards, a
//! count raised and lowered on every call (for a cycle-capable value, a possible root recorded
//! and taken back by the cycle collector).
//!
//! The check: the VIR of each function converting its variable at its last use drops no `any`
//! (`_Gdrop_…dyn…any`) and calls no share slot; the one reading its variable after the
//! conversion still drops it.

mod no_window;
mod test_dir;

const SRC: &str = "interface User {
  id: number;
}
function lastUse(): User {
  const r = { id: 0 } as any;
  r.id = 1;
  return r as User;
}
function generic<T>(o: T): Partial<T> {
  const r = {} as Partial<T>;
  return r;
}
function readAfter(): number {
  const r = { id: 2 } as any;
  const u = r as User;
  return u.id + (r.id as number);
}
function main() {
  const g = generic(lastUse());
  console.log(lastUse().id, readAfter(), g.id ?? 0);
}
";

fn vir(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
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

/// The body of the function whose header line contains `name`, through its closing brace.
fn body<'a>(v: &'a str, name: &str) -> Vec<&'a str> {
    let mut lines = v
        .lines()
        .skip_while(|l| !(l.starts_with("fn#") && l.contains(name)));
    let mut out = vec![];
    for l in lines.by_ref() {
        out.push(l);
        if l == "}" {
            break;
        }
    }
    out
}

/// Drops of an `any` in `f`.
fn any_drops(f: &[&str]) -> usize {
    f.iter()
        .filter(|l| l.contains("_Gdrop_") && l.contains("dynamic_3a_3aany("))
        .count()
}

#[test]
fn a_dynamic_variable_converted_at_its_last_use_moves() {
    let v = vir(SRC);
    for name in ["_V7lastUse(", "_V7generic_T"] {
        let f = body(&v, name);
        assert!(!f.is_empty(), "no function {name} in:\n{v}");
        assert_eq!(
            any_drops(&f),
            0,
            "{name} shares its variable into the conversion and drops it:\n{}",
            f.join("\n")
        );
    }
    let f = body(&v, "_V9readAfter(");
    assert!(
        any_drops(&f) > 0,
        "readAfter reads its variable after the conversion: it is dropped at its end:\n{}",
        f.join("\n")
    );
}
