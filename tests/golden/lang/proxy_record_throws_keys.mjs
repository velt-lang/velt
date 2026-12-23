// What a proxy's traps throw during a keyed operation on a typed record reaches the `catch`
// around it (#5424), with string, literal, symbol and `string | symbol` keys, in the reading
// function or one that calls it.

const sym = Symbol("s");

const p = new Proxy({ a: 1 }, {
  get(t, k) {
    if (k === "ok") {
      return 7;
    }
    throw new Error("get " + String(k));
  },
  set(t, k, v) {
    if (k === "no" || k === sym) {
      return false;
    }
    throw new Error("set " + String(k) + v);
  },
  has(t, k) {
    throw new Error("has " + String(k));
  },
  deleteProperty(t, k) {
    if (k === "no") {
      return false;
    }
    throw new Error("delete " + String(k));
  },
  getOwnPropertyDescriptor(t, k) {
    throw new Error("descriptor " + String(k));
  },
});
const r = p;
const plain = { a: 1 };

function read(x, k) {
  return x[k];
}

function strings(x, k) {
  try {
    console.log(read(x, k));
  } catch (e) {
    console.log((e).message);
  }
  try {
    console.log(x.a);
  } catch (e) {
    console.log((e).message);
  }
  try {
    x[k] = 5;
    console.log("written");
  } catch (e) {
    console.log((e).message);
  }
  try {
    x.a += 1;
    console.log("added");
  } catch (e) {
    console.log((e).message);
  }
  try {
    console.log(k in x);
  } catch (e) {
    console.log((e).message);
  }
  try {
    console.log("a" in x);
  } catch (e) {
    console.log((e).message);
  }
  try {
    console.log(Object.hasOwn(x, k));
  } catch (e) {
    console.log((e).message);
  }
  try {
    console.log(Object.getOwnPropertyDescriptor(x, k)?.enumerable);
  } catch (e) {
    console.log((e).message);
  }
  try {
    delete x[k];
    console.log("deleted");
  } catch (e) {
    console.log((e).message);
  }
}

function symbols(x, k) {
  try {
    console.log(x[k]);
  } catch (e) {
    console.log((e).message);
  }
  try {
    x[k] = 5;
    console.log("written");
  } catch (e) {
    console.log((e).message);
  }
  try {
    console.log(k in x);
  } catch (e) {
    console.log((e).message);
  }
  try {
    console.log(Object.hasOwn(x, k));
  } catch (e) {
    console.log((e).message);
  }
  try {
    delete x[k];
    console.log("deleted");
  } catch (e) {
    console.log((e).message);
  }
}

strings(r, "x");
strings(r, "ok");
strings(r, "no");
strings(plain, "x");
symbols(p, sym);
symbols(p, "q");
symbols({ a: 1 }, sym);
symbols({ a: 1 }, "a");
