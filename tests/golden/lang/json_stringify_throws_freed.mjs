// Node twin of json_stringify_throws_freed.velt.
class Bad {
  toJSON() {
    throw new RangeError("bad toJSON");
  }
}

function anyMade() {
  return { p: 1, l: [1, 2], b: new Bad(), q: { r: "s" } };
}

function getter() {
  return {
    keep: ["a"],
    get bad() {
      throw new Error("x");
    },
    after: ["b"],
  };
}

function typed() {
  try {
    return JSON.stringify({ a: [new Bad(), new Bad()] });
  } catch (e) {
    return String(e);
  }
}

function dynamic(v) {
  try {
    return JSON.stringify(v);
  } catch (e) {
    return String(e);
  }
}

function replaced(v) {
  try {
    return JSON.stringify(v, (k, x) => x, 1);
  } catch (e) {
    return String(e);
  }
}

for (let i = 0; i < 3; i++) {
  console.log(typed());
  console.log(dynamic(anyMade()));
  console.log(dynamic(getter()));
  console.log(replaced(anyMade()));
  console.log(replaced(getter()));
  console.log(dynamic([BigInt(5), "x"]));
}
