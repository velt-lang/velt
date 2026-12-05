// Node twin of catch_type_error_outer_state.velt.

function bad() {
  return {
    toString() {
      return {};
    },
    valueOf() {
      return {};
    },
  };
}

function show(w, e) {
  console.log(w, e instanceof TypeError, (e).message);
}

let g = 1;
let hits = 0;

function globalInTry() {
  const o = bad();
  try {
    g = 2;
    console.log(`x ${o}`);
  } catch (e) {
    show("global " + g, e);
    hits += 1;
  }
}

class Counter {
  n = 0;
  label = "";

  bump() {
    const o = bad();
    try {
      this.n++;
      console.log(`x ${o}`);
    } catch (e) {
      show("method " + this.n, e);
      this.label = "caught";
    }
  }

  read() {
    const o = bad();
    try {
      console.log(`x ${o}`);
    } catch (e) {
      show("read", e);
      console.log(this.n, this.label);
    }
  }
}

function destructured() {
  const o = bad();
  let [p, q] = [1, 2];
  const { a } = { a: "z" };
  try {
    p = 3;
    console.log(`x ${o}`);
  } catch (e) {
    show("destr " + p + q + a, e);
    q = 4;
  }
  console.log(p, q);
}

function assignInCatch() {
  const o = bad();
  let msg = "none";
  try {
    console.log(`x ${o}`);
  } catch (e) {
    msg = (e).message;
  }
  console.log(msg);
}

async function tick(k) {
  return k + 1;
}

async function assignAfterAwait() {
  const o = bad();
  let k = 0;
  try {
    console.log(`x ${o}`);
  } catch (e) {
    show("await", e);
    k = await tick(k);
  }
  console.log(k);
}

function closureAssigns() {
  const o = bad();
  let k = 0;
  try {
    const f = () => {
      k++;
    };
    f();
    console.log(`x ${o}`);
  } catch (e) {
    show("closure " + k, e);
  }
  console.log(k);
}

function closureChanges() {
  const o = bad();
  const xs = [];
  try {
    [2, 3].forEach((v) => {
      xs.push(v);
    });
    console.log(`x ${o}`);
  } catch (e) {
    show("push " + xs.length, e);
  }
  console.log(xs.join(","));
}

function switchReturns(n) {
  const o = bad();
  try {
    switch (n) {
      case 1:
        return `${o}`.length;
      default:
        return 0;
    }
  } catch (e) {
    show("switch", e);
  }
  return -1;
}

function switchReturnsVoid(n) {
  const o = bad();
  try {
    switch (n) {
      case 1:
        console.log(`${o}`);
        return;
    }
  } catch (e) {
    show("switch void", e);
  }
  console.log("after");
}

function switchBreaks() {
  const o = bad();
  let total = 0;
  for (const n of [1, 2]) {
    try {
      switch (n) {
        case 1:
          total += 1;
          break;
        default:
          console.log(`${o}`);
          continue;
      }
    } catch (e) {
      show("switch loop", e);
    }
  }
  return total;
}

// The `catch` narrows `s` otherwise than the `try`'s end: its variable stays `never` (the error
// would end the program), and the code after the `try` reads `s` as the `try` leaves it.
function narrowedInCatch(v) {
  let s = "a";
  try {
    console.log(`x ${v}`);
  } catch (e) {
    show("narrowed", e);
    s = null;
  }
  console.log(s === null ? "null" : s.length);
}

// The same with the assignment before the variable's use, which a `never` variable's check
// meets too: the `catch` takes the `TypeError`, and `s` after the `try` is what either path
// leaves (the narrowing the assignment brings ends with the `catch`).
function narrowedFirst(v) {
  let s = "a";
  try {
    console.log(`x ${v}`);
  } catch (e) {
    s = null;
    show("narrowed first", e);
  }
  console.log(s === null ? "null" : s.length);
}

function assignedInTry(v) {
  let n = 1;
  let s = "a";
  let x = 1;
  try {
    s = s + "b";
    n = 2;
    console.log(`x ${v}`);
    x = 3;
  } catch (e) {
    show("assigned " + s.length, e);
  }
  console.log(n, s.length, x);
}

function memberAndBack(v) {
  let x = 1;
  try {
    x = "s";
    console.log(`x ${v}`);
    x = 2;
  } catch (e) {
    show("member", e);
    console.log(typeof x, x);
  }
  console.log(typeof x === "string" ? x.length : x + 1);
}

function closureClears(v) {
  let s = "a";
  const clear = () => {
    s = null;
  };
  try {
    s = "bb";
    clear();
    console.log(`x ${v}`);
  } catch (e) {
    show("c " + s, e);
  }
  console.log(s);
}

function closureClearsInTry(v) {
  let s = "a";
  try {
    s = "bb";
    const clear = () => {
      s = null;
    };
    clear();
    console.log(`x ${v}`);
  } catch (e) {
    show("c " + s, e);
  }
  console.log(s);
}

function callbackClears(v) {
  let s = "a";
  try {
    s = "bb";
    [1].forEach(() => {
      s = null;
    });
    console.log(`x ${v}`);
  } catch (e) {
    show("c " + s, e);
  }
  console.log(s);
}

async function main() {
  globalInTry();
  console.log(g, hits);
  const c = new Counter();
  c.bump();
  c.read();
  destructured();
  assignInCatch();
  await assignAfterAwait();
  closureAssigns();
  closureChanges();
  console.log(switchReturns(1), switchReturns(2));
  switchReturnsVoid(1);
  switchReturnsVoid(2);
  console.log(switchBreaks());
  narrowedInCatch("ok");
  narrowedFirst("ok");
  narrowedFirst(bad());
  assignedInTry("ok");
  assignedInTry(bad());
  memberAndBack("ok");
  memberAndBack(bad());
  closureClears("ok");
  closureClears(bad());
  closureClearsInTry("ok");
  callbackClears("ok");
  callbackClears(bad());
}

main();
