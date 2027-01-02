//! `llc` takes a large release module in parts (velt_codegen_llvm `llc/parts.rs`), apart from
//! wasm_goldens.rs (its size).

use super::own_build_dir;
use super::wasm_tools::{build_runtime, missing_tools, root};

/// A program in parts of 16 KB (`$VELT_LLC_PART_KB`) prints what it prints as one part, its
/// module is as large but for a few bytes, and two builds give the same bytes. Tasks, strings, a
/// regular expression and a class's descriptor cross the parts.
#[test]
fn a_program_in_parts_is_the_same_program() {
    let (target, runner) = ("wasm32-wasip1", "wasmtime");
    if let Some(missing) = missing_tools(target, runner) {
        eprintln!("note: {missing} not available; skipping a program in parts on {target}");
        return;
    }
    let root = root();
    build_runtime(&root, target);
    let src = r#"class Shape {
  constructor(public name: string, public sides: number) {}
  describe(): string { return `${this.name} has ${this.sides}`; }
}

class Round extends Shape {
  constructor() { super("circle", 0); }
  override describe(): string { return `${super.describe()}, and is round`; }
}

async function main() {
  const shapes: Shape[] = [new Shape("square", 4), new Round()];
  const told = await spawn(async () => "from a task".toUpperCase());
  for (const shape of shapes) console.log(shape.describe().replace(/[aeiou]/g, "-"));
  const counts = new Map<string, number>();
  for (const word of "a b a c b a".split(" ")) counts.set(word, (counts.get(word) ?? 0) + 1);
  console.log(JSON.stringify([...counts]), told, 0.1 + 0.2);
  const anything: any = { shapes: shapes.length, list: [1, "two", null] };
  console.log(anything);
}
"#;
    let work = own_build_dir(&root, "golden-work-parts", target);
    std::fs::write(work.join("main.velt"), src).expect("write main.velt");
    let build = |name: &str, variable: (&str, &str)| {
        let built = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "--release", "--target", target, "main.velt", "-o"])
            .arg(format!("{name}.wasm"))
            .env_remove("VELT_CODEGEN_UNITS")
            .env_remove("VELT_CODEGEN_GROUPS")
            // The same program whatever the build cache holds of std.
            .env("VELT_PREBUILT_HOOKS", "0")
            .env(variable.0, variable.1)
            .current_dir(&work)
            .output()
            .expect("run velt");
        let said = String::from_utf8_lossy(&built.stderr);
        assert!(built.status.success(), "{name}: {:?}\n{said}", built.status);
        let objects = (std::fs::read_dir(&work).expect("its directory").flatten())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with(&format!("{name}.")) && n.ends_with(".o"))
            .count();
        let module = work.join(format!("{name}.wasm"));
        let run = crate::no_window::command("wasmtime")
            .arg("run")
            .arg(&module)
            .output()
            .expect("run wasmtime");
        let said = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "{name}: {:?}\n{said}", run.status);
        let out = String::from_utf8_lossy(&run.stdout).into_owned();
        (objects, out, std::fs::read(&module).expect("the module"))
    };
    let (objects, whole, bytes) = build("whole", ("VELT_CODEGEN_UNITS", "1"));
    assert_eq!(objects, 1);
    assert!(whole.starts_with("sq--r- h-s 4\n"), "{whole}");
    let (objects, out, in_parts) = build("parts", ("VELT_LLC_PART_KB", "16"));
    assert!(objects > 4, "{objects} objects");
    assert_eq!(out, whole);
    let more = in_parts.len().abs_diff(bytes.len());
    assert!(
        more * 100 < bytes.len(),
        "{} and {} bytes",
        bytes.len(),
        in_parts.len()
    );
    let (_, _, again) = build("parts", ("VELT_LLC_PART_KB", "16"));
    assert!(again == in_parts, "two builds, not the same bytes");
    let _ = std::fs::remove_dir_all(&work);
}
