//! A C call given several `NativeHandle`s leaves each of them, also where the release of one throws
//! (velt_vir `lower/c_handles.rs`, std/ffi/native_handle.velt `handlesLeave`): all are closed while C
//! runs, by a closure it calls, so the call's end is what releases them.

use super::native::{helper_project, modes, run};
use super::{test_dir, text, zig_env};

const HEADER: &str = "typedef struct thing thing;
typedef void (*while_fn)(void *);
thing *h_new(void);
void h_free(thing *t);
int h_three(thing *a, thing *b, thing *c, while_fn f, void *ctx);
";

const SOURCE: &str = "#include \"h.h\"
#include <stdlib.h>
struct thing { int n; };
thing *h_new(void) { thing *t = malloc(sizeof *t); t->n = 7; return t; }
void h_free(thing *t) { t->n = 0; free(t); }
int h_three(thing *a, thing *b, thing *c, while_fn f, void *ctx) {
  f(ctx);
  return a->n + b->n + c->n;
}
";

const LIB: &str = r#"import { CallbackContext, CFunction, NativeCallback, NativeHandle, Ptr } from "velt/ffi";

type While = (ctx: CallbackContext) => void;
declare c type thing;
declare c("h") function h_new(): Ptr<thing> | null;
declare c("h") function h_free(t: Ptr<thing>): void;
declare c("h") function h_three(
  a: Ptr<thing>,
  b: Ptr<thing>,
  c: Ptr<thing>,
  f: CFunction<While>,
  ctx: CallbackContext,
): i32;

/** A thing whose release says so, and throws where `bad` has its name. */
function make(name: string, bad: string): NativeHandle<thing> {
  // SAFETY: a fresh thing, whose only owner is the handle.
  const t = unsafe { h_new() }!;
  return new NativeHandle<thing>(t, (t) => {
    // SAFETY: from `h_new`, freed once.
    unsafe {
      h_free(t);
    }
    console.log(`released ${name}`);
    if (bad.includes(name)) {
      throw new Error(`bad ${name}`);
    }
  });
}

const open: NativeHandle<thing>[] = [];

/** Three things, closed by what C calls while it has them; the sum of what it read of them after. */
export function closedMeanwhile(bad: string): i32 {
  open.length = 0;
  open.push(make("a", bad), make("b", bad), make("c", bad));
  using f = new NativeCallback<While>(() => {
    for (const h of open) {
      h.dispose();
    }
  });
  // SAFETY: the things are kept until the call ends, and the callback until this function does.
  return unsafe { h_three(open[0], open[1], open[2], f.fn, f.context) };
}
"#;

const MAIN: &str = r#"import { closedMeanwhile } from "h";

function main() {
  for (const bad of ["", "a", "b", "c", "abc"]) {
    try {
      console.log("sum", closedMeanwhile(bad));
    } catch (e) {
      console.log("caught", (e as Error).message);
    }
  }
}
"#;

#[test]
fn a_call_leaves_every_handle_whatever_a_release_throws() {
    if zig_env::zig("build a C source given handles").is_none() {
        return;
    }
    let dir = test_dir::TestDir::new();
    helper_project(dir.path(), MAIN);
    for (file, source) in [
        ("h/src/lib.velt", LIB),
        ("h/native/h.h", HEADER),
        ("h/native/h.c", SOURCE),
    ] {
        std::fs::write(dir.path().join(file), source).unwrap();
    }
    let released = "released a\nreleased b\nreleased c\n";
    let want: String = [
        "sum 21",
        "caught bad a",
        "caught bad b",
        "caught bad c",
        "caught bad c",
    ]
    .iter()
    .map(|end| format!("{released}{end}\n"))
    .collect();
    for args in modes() {
        let env = [("VELT_DEBUG_ALLOC", "1"), ("VELT_RC_STATS", "1")];
        let o = run(dir.path(), args, &env);
        let all = text(&o);
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            want,
            "velt {args:?}:\n{all}"
        );
        assert_eq!(o.status.code(), Some(0), "velt {args:?}:\n{all}");
        assert!(!all.contains("velt debug-alloc:"), "velt {args:?}:\n{all}");
        let blocks = all
            .split_whitespace()
            .find_map(|w| w.strip_prefix("blocks="));
        let (made, freed) = blocks.and_then(|b| b.split_once('/')).expect(&all);
        assert_eq!(made, freed, "velt {args:?}: blocks allocated/freed:\n{all}");
    }
}
