// Node twin of catch_type_error_paths.velt.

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

function assignOuter() {
  const o = bad();
  let out = "";
  try {
    out = `x ${o}`;
  } catch (e) {
    show("assign", e);
  }
  console.log(`[${out}]`);
}

function counterInTry() {
  const o = bad();
  let k = 0;
  try {
    k++;
    console.log(`x ${o}`);
  } catch (e) {
    show("counter " + k, e);
  }
}

function closureInTry() {
  const o = bad();
  try {
    const xs = [1].map((k) => k + 1);
    console.log(`x ${o}`, xs);
  } catch (e) {
    show("closure", e);
  }
}

function outerLetInCatch() {
  const o = bad();
  let i = 0;
  try {
    console.log(`x ${o}`);
  } catch (e) {
    show("W " + i, e);
    show(`R ${i}`, e);
  }
}

function forLet() {
  const o = bad();
  for (let i = 0; i < 2; i++) {
    try {
      console.log(`x ${o}`);
    } catch (e) {
      show("L " + i, e);
    }
  }
}

function symbolList() {
  let i = 0;
  try {
    const s = Symbol("s");
    console.log(String([s]));
  } catch (e) {
    show("X " + i, e);
  }
}

function numberOfSymbol() {
  let n = 0;
  const s = Symbol("s");
  try {
    n = 1;
    console.log(Number(s));
  } catch (e) {
    show("N " + n, e);
  }
}

function looseEq() {
  let i = 0;
  try {
    const o = bad();
    console.log(o == 1);
  } catch (e) {
    show("Z " + i, e);
  }
}

function notAFunction() {
  const o = { foo: 1 };
  let out = "";
  try {
    out = o.foo();
  } catch (e) {
    show("not fn", e);
  }
  console.log(`[${out}]`);
}

function constField() {
  const o = { foo: 1 };
  const box = { n: 0 };
  try {
    box.n = 5;
    o.foo();
  } catch (e) {
    show("const field " + box.n, e);
  }
}

function lateAssignedInTry() {
  const o = { foo: 1 };
  let x;
  try {
    x = 1;
    o.foo();
  } catch (e) {
    show("late try", e);
    return;
  }
  console.log(x);
}

function narrowedInTry() {
  const o = { foo: 1 };
  let s = null;
  try {
    s = "abc";
    o.foo();
  } catch (e) {
    show("narrow", e);
  }
  if (s !== null) {
    console.log(s.length);
  }
}

function narrowedBefore(v) {
  const o = { foo: 1 };
  if (v !== null) {
    try {
      o.foo();
    } catch (e) {
      show("before", e);
      console.log(v.length);
    }
  }
}

function inferredReturn() {
  const o = { foo: 1 };
  let v = 1;
  try {
    v = 2;
    o.foo();
  } catch (e) {
    show("ret", e);
    return v;
  }
  return v;
}

// A `return`, `break` or `continue` in the `try`: the paths that leave by it don't meet the
// `catch`'s. A `try` that always returns (from a loop) lets the `catch` go on to the code after
// it, as in Node (a function without a `return` there is refused, as tsc refuses it).
function returnFromLoop() {
  const o = bad();
  try {
    while (true) {
      const s = `${o}`;
      return s.length;
    }
  } catch (e) {
    const m = e.message;
    console.log("loop return", m);
  }
  return 0;
}

function breakInTry() {
  const o = bad();
  let n = 0;
  try {
    for (let i = 0; i < 3; i++) {
      if (i === 1) {
        break;
      }
      n += `${o}`.length;
    }
  } catch (e) {
    show("break", e);
  }
  return n;
}

function continueInTry() {
  const o = bad();
  let n = 0;
  try {
    for (let i = 0; i < 3; i++) {
      if (i === 0) {
        continue;
      }
      n += `${o}`.length;
    }
  } catch (e) {
    show("continue", e);
  }
  return n;
}

function earlyReturn(early) {
  const o = bad();
  try {
    if (early) {
      return 5;
    }
    console.log(`${o}`);
  } catch (e) {
    show("early", e);
  }
  return 0;
}

assignOuter();
counterInTry();
closureInTry();
outerLetInCatch();
forLet();
symbolList();
numberOfSymbol();
looseEq();
notAFunction();
constField();
lateAssignedInTry();
narrowedInTry();
narrowedBefore("xy");
console.log(inferredReturn());
console.log(returnFromLoop(), breakInTry(), continueInTry(), earlyReturn(true), earlyReturn(false));
console.log("done");
