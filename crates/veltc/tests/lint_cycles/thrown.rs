//! A class of the cycle that crosses to another task only as an error that was thrown.

use super::*;

/// A caught error is an `Error`, whatever class was thrown (#7066): where one goes to another task,
/// so may each class the program throws, which gets no `weak` edit then.
#[test]
fn a_thrown_class_of_a_crossing_error_gets_no_edit() {
    let dir = test_dir::TestDir::new();
    let src = "class Failure extends Error {
  parent: Failure | null = null;
  children: Failure[] = [];
  add(c: Failure): void {
    c.parent = this;
    this.children.push(c);
  }
}

function fail(): never {
  const f = new Failure(\"root\");
  f.add(new Failure(\"leaf\"));
  throw f;
}

async function text(e: Error): Promise<string> {
  return e.message;
}

async function main(): Promise<void> {
  try {
    fail();
  } catch (e) {
    console.log(await spawn(text(e)));
  }
}
";
    let d = |src: &str| {
        let found = findings(dir.path(), src);
        (found
            .iter()
            .find(|d| at(src, d).starts_with("parent:"))
            .cloned())
        .unwrap_or_else(|| panic!("nothing at `parent`: {found:#?}"))
    };
    let crosses = d(src);
    assert!(no_fix(&crosses), "{crosses}");
    let notes = crosses["notes"].to_string();
    assert!(notes.contains("goes to another task"), "{notes}");
    // Handled where it is caught, it doesn't cross.
    let stays = d(&src.replace("await spawn(text(e))", "e.message"));
    weak_edit(&stays);
}
