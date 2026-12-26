//! A class table holds clone, format and transfer glue only for the operations the program
//! performs on objects of that class through their header (velt_vir `glue/slot_uses.rs`): a
//! hierarchy that is never logged, cloned or sent compiles none of the three.

mod no_window;
mod test_dir;

/// The VIR of `src`, compiled as `main.velt`.
fn vir_of(src: &str) -> String {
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

/// The functions of `vir` whose symbol starts with `prefix` and names `class`.
fn glue(vir: &str, prefix: &str, class: &str) -> usize {
    vir.lines()
        .filter(|l| l.starts_with("fn#"))
        .filter(|l| l.contains(prefix) && l.contains(class))
        .count()
}

const HIERARCHY: &str = "
class Animal {
  name: string;
  constructor(name: string) {
    this.name = name;
  }
  sound(): string {
    return \"...\";
  }
}

class Dog extends Animal {
  override sound(): string {
    return \"woof\";
  }
}

function pick(i: number): Animal {
  return i > 0 ? new Dog(\"rex\") : new Animal(\"generic\");
}
";

#[test]
fn unused_operations_have_no_glue() {
    let vir = vir_of(&format!(
        "{HIERARCHY}\nconsole.log(pick(1).sound() + pick(0).sound());\n"
    ));
    for prefix in ["_Gobjformat", "_Gobjclone", "_Gobjtransfer"] {
        assert_eq!(glue(&vir, prefix, "Dog"), 0, "{prefix} Dog");
        assert_eq!(glue(&vir, prefix, "Animal"), 0, "{prefix} Animal");
    }
    // Drop glue stays: every object is dropped through its table.
    assert!(glue(&vir, "_Gobjdrop", "Dog") > 0);
}

/// Logging a base-class value reaches the subclasses' format glue (the object may be a `Dog`),
/// and nothing else.
#[test]
fn a_logged_base_keeps_its_subclasses_format_glue() {
    let vir = vir_of(&format!("{HIERARCHY}\nconsole.log(pick(1));\n"));
    assert!(glue(&vir, "_Gobjformat", "Dog") > 0);
    assert!(glue(&vir, "_Gobjformat", "Animal") > 0);
    assert_eq!(glue(&vir, "_Gobjclone", "Dog"), 0);
    assert_eq!(glue(&vir, "_Gobjtransfer", "Dog"), 0);
}

/// Logging a subclass value keeps that subclass's format glue; its base, never logged as such,
/// has none.
#[test]
fn a_logged_subclass_keeps_only_its_own_format_glue() {
    let vir = vir_of(&format!(
        "{HIERARCHY}\nconst d: Dog = new Dog(\"rex\");\nconsole.log(d);\nconsole.log(pick(0).sound());\n"
    ));
    assert!(glue(&vir, "_Gobjformat", "Dog") > 0);
    assert_eq!(glue(&vir, "_Gobjformat", "Animal"), 0);
}

/// Two classes that only hold each other, one through an interface, keep no glue for one another:
/// the glue of the one dispatches on the other, but nothing the program runs asks for either.
#[test]
fn classes_that_hold_each_other_keep_no_unused_glue() {
    let vir = vir_of(
        "
interface Source {
  next(): number;
}
class Reply {
  source: Source | null = null;
  size(): number {
    return this.source?.next() ?? 0;
  }
}
class LongReply extends Reply {
  override size(): number {
    return 2;
  }
}
class Body implements Source {
  reply: Reply;
  constructor(reply: Reply) {
    this.reply = reply;
  }
  next(): number {
    return this.reply.size();
  }
}
function pick(i: number): Reply {
  return i > 0 ? new LongReply() : new Reply();
}
const r = pick(0);
r.source = new Body(pick(1));
console.log({ size: r.size() });
",
    );
    for prefix in [
        "_Gobjformat",
        "_Gdynformat",
        "_Gobjclone",
        "_Gdynclone",
        "_Gobjtransfer",
        "_Gdyntransfer",
    ] {
        for class in ["Reply", "Body"] {
            assert_eq!(glue(&vir, prefix, class), 0, "{prefix} {class}");
        }
    }
}

/// A table made before the first log of its class's base gets the entry then, and one made after
/// it has the entry from the start: each object is logged as what it is.
#[test]
fn a_table_made_before_the_first_log_has_its_glue() {
    let vir = vir_of(&format!(
        "{HIERARCHY}\nconst early = pick(1);\nfunction log(a: Animal): void {{ console.log(a); }}\nlog(early);\n\
         class Cat extends Animal {{ override sound(): string {{ return \"meow\"; }} }}\nlog(new Cat(\"tom\"));\n"
    ));
    for class in ["Animal", "Dog", "Cat"] {
        assert!(glue(&vir, "_Gobjformat", class) > 0, "{class}");
    }
}
