//! A program with an error, whose errors of calls through `any` and of refused writes were turned off
//! when the check starts over with the strict rule for `catch`es: they stay off. The process-wide
//! round counter (`velt_sema::check_rounds`) counts the rounds of one program: this file has one
//! test.

mod common;

use common::programs::err_src;

/// `handler` is declared twice.
const PROGRAM: &str = r#"
import { installOnWorkers } from "velt/task";

const workers = installOnWorkers({ n: 1 });

function run(job: () => Promise<number>): Promise<number> {
  return workers.spawnOn(0, (x) => job());
}

class Gate {
  constructor(public n: number) {}
  w(): number {
    if (this.n < 0) {
      throw new RangeError("below");
    }
    return this.n;
  }
}

interface Clip {
  set: (text: string) => void;
  ask: () => string;
}

class AppWindow {
  constructor(public clip: Clip) {}
}

class Signal {
  value = "";
}

function inMemory(): Clip {
  const held = new Signal();
  return {
    set: (text) => {
      held.value = text;
    },
    ask: () => held.value,
  };
}

class WindowError extends Error {
  constructor(m: string, public win: AppWindow) {
    super(m);
  }
}

let handler: ((e: Error) => void) | null = null;

function reporter(): (error: Error) => void {
  return (error: Error) => {
    if (handler === null) {
      throw error;
    }
    handler(error);
  };
}

function read(x: any): number {
  return x.w() as number;
}

async function reads(x: any): Promise<number> {
  await null;
  return read(x);
}

function safeLen(x: any): number {
  let total: number;
  try {
    total = x.items.length as number;
  } catch (e) {
    console.log((e as Error).message);
    total = 0;
  }
  return total;
}

console.log(safeLen({ items: [1] }));

function via(x: any): number {
  try {
    return x.w() as number;
  } catch (e) {
    const fail = () => {
      throw e;
    };
    fail();
    return 0;
  }
}

console.log(via(new Gate(1)));

function len2(x: any): number {
  let n: number;
  try {
    const g = x.w() as number;
    n = (x as { n: number }).n + g;
  } catch (e) {
    console.log((e as Error).message);
    n = 0;
  }
  return n;
}

console.log(len2(new Gate(1)));

class Denied extends Error {}

function answer(name: string): Record<string, string> {
  const headers: Record<string, string> = {};
  headers[name] = "yes";
  return headers;
}

function handler(): (name: string) => Record<string, string> throws Denied {
  return (name) => {
    if (name === "") {
      throw new Denied("no");
    }
    return answer(name);
  };
}

const heldR: any = { a: 1 };
const viewR = heldR as Record<string, any>;
console.log(handler()("accept")["accept"], viewR["a"]);
const win = new AppWindow(inMemory());
console.log(new WindowError("a", win).message);
const pending = reads(new Gate(4));
try {
  reporter()(new Error("x"));
} catch (e) {
  console.log("caught");
}
win.clip.set("a");
console.log(await run(async () => await pending));
"#;

#[test]
fn the_strict_check_keeps_what_the_checks_before_turned_off() {
    let before = velt_sema::check_rounds();
    let errors = err_src(PROGRAM);
    assert!(
        errors.contains("`handler` is defined multiple times"),
        "{errors}"
    );
    // 14 when it turns them off again one step after the other.
    let rounds = velt_sema::check_rounds() - before;
    assert!(rounds <= 8, "{rounds} rounds");
}
