// A thrown value that is no `Error` and whose `toString`, or whose proxy's trap, throws.
class Loud {
  constructor(n) {
    this.n = n;
  }
  toString() {
    if (this.n > 1) {
      throw new RangeError(`no text for ${this.n}`);
    }
    return `loud ${this.n}`;
  }
}

const silent = new Proxy({ a: 1 }, {
  get(t, k) {
    if (k === "a") {
      return t[k];
    }
    throw new TypeError("trapped");
  },
});

function raise(v) {
  throw v;
}

for (const v of [new Loud(1), new Loud(2), silent, "plain", 3]) {
  try {
    raise(v);
  } catch (e) {
    console.log(e === v, e instanceof Error);
    try {
      console.log(String(e));
    } catch (inner) {
      console.log("caught", inner.name, inner.message);
    }
    try {
      console.log(`${e}`);
    } catch (inner) {
      console.log("caught", inner.name, inner.message);
    }
  }
}
console.log(silent.a);
