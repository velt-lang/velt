// A replacer visits the enumerable keys, including a name assigned after construction.
class Trouble extends Error {
  code = 7;
}

function report(e) {
  console.log(JSON.stringify({ e }, (key, value) => value));
}

report(new Error("m"));
const t = new Trouble("hidden");
t.name = "visible";
report(t);
console.log(JSON.stringify(t, (key, value) => value));

class Custom extends Error {
  toJSON(key) {
    return "custom " + key;
  }
}
report(new Custom("m"));

class Skipped extends Error {
  toJSON() {
    return undefined;
  }
}
function inObject(value) {
  console.log(JSON.stringify({ value, tail: 1 }));
}
inObject(new Skipped());
inObject(t);

// A missing result omits the member. A null result and an array slot stay.
class Hidden {
  toJSON(key) {
    console.log("hook", key);
    return undefined;
  }
}

class Kept {
  toJSON(key) {
    return key == "n" ? null : "text";
  }
}

const h = new Hidden();
const k = new Kept();
console.log(JSON.stringify({ first: h, n: k, middle: h, last: k, end: h }));
console.log(JSON.stringify([h, k]));
console.log(JSON.stringify({ h }, (key, value) => value));
console.log(JSON.stringify({ h, k }, ["k", "h"]));
const bag = { one: h, two: h };
console.log(JSON.stringify(bag));
const a = h;
console.log(JSON.stringify({ a, keep: 3 }));
const obj = { a, keep: 3 };
console.log(JSON.stringify(obj));

const own = {
  toJSON() {
    return undefined;
  },
};
console.log(JSON.stringify({ own, keep: 4 }));
const filtered = {
  get skip() {
    console.log("unexpected getter");
    return h;
  },
  k,
};
console.log(JSON.stringify(filtered, ["k"]));
console.log(JSON.stringify({ h }, (key, value) => key == "h" ? "back" : value));

class Outer {
  toJSON() {
    return h;
  }
}
console.log(JSON.stringify({ outer: new Outer() }));

class Bad {
  toJSON() {
    throw new Error("failed");
  }
}
try {
  console.log(JSON.stringify({ bad: new Bad(), after: h }));
} catch (e) {
  console.log(e.message);
}
