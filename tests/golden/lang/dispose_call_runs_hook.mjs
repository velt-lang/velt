// Node twin of dispose_call_runs_hook.velt: the program as JavaScript with `main();` appended,
// the `using` block written as the try/finally it stands for; prints dispose_call_runs_hook.out on
// Node 22.
class Res {
  n = 0;
  close() {
    this[Symbol.dispose]();
    console.log("close done");
  }
  [Symbol.dispose]() {
    console.log("dispose", this.n);
    this.n += 1;
  }
}

class Holder {
  res = new Res();
}

class Base {
  count = 0;
  [Symbol.dispose]() {
    this.count += 1;
    console.log("base dispose", this.count);
  }
}

class Derived extends Base {
  [Symbol.dispose]() {
    console.log("derived dispose");
    super[Symbol.dispose]();
  }
}

class Thrower {
  [Symbol.dispose]() {
    console.log("thrower dispose");
    throw new Error("boom");
  }
}

class Box {
  v;
  constructor(v) {
    this.v = v;
  }
  [Symbol.dispose]() {
    console.log("box dispose", this.v);
  }
}

const pool = [];
class Pooled {
  [Symbol.dispose]() {
    console.log("pooled back");
    pool.push(this);
  }
}

function* steps(r) {
  r[Symbol.dispose]();
  yield r.n;
}

async function later(r) {
  await Promise.resolve();
  r.close();
}

function main() {
  // `this` in a method.
  const a = new Res();
  a.close();
  console.log("after close", a.n);

  // A local used afterwards, one another variable holds, a field, a closure's capture.
  const used = new Res();
  used[Symbol.dispose]();
  console.log("used after", used.n);
  const first = new Res();
  const second = first;
  first[Symbol.dispose]();
  console.log("other holder", second.n);
  const h = new Holder();
  h.res[Symbol.dispose]();
  console.log("field", h.res.n);
  const captured = new Res();
  const read = () => captured.n;
  captured[Symbol.dispose]();
  console.log("captured", read());

  // A dead local, an override through the base type (twice), a hook that throws.
  const dead = new Base();
  dead[Symbol.dispose]();
  const b = new Derived();
  b[Symbol.dispose]();
  b[Symbol.dispose]();
  console.log("derived count", b.count);
  const t = new Thrower();
  try {
    t[Symbol.dispose]();
  } catch (e) {
    console.log("caught", (e).message);
  }

  // A generic class held by an array, a hook that keeps `this`.
  const bx = new Box("s");
  const keep = [bx];
  bx[Symbol.dispose]();
  console.log("box kept", keep.length);
  const p = new Pooled();
  p[Symbol.dispose]();
  console.log("pool", pool.length);

  // In a generator.
  const gr = new Res();
  for (const n of steps(gr)) {
    console.log("generator", n);
  }
  console.log("generator res", gr.n);

  // In a `using` block: the method's call and the block's end each run the hook.
  {
    const u = new Res();
    try {
      u.close();
      console.log("in block", u.n);
    } finally {
      u[Symbol.dispose]();
    }
  }
  console.log("after block");

  // After an `await`.
  const r = new Res();
  later(r).then(() => console.log("async done", r.n));
  console.log("main end");
}

main();
