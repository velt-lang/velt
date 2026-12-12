// Node twin of json_stringify_throws.velt.
class Bad {
  a = 1;
  toJSON() {
    throw new RangeError("bad toJSON");
  }
}

class Node1 {
  name;
  next = null;
  constructor(name) {
    this.name = name;
  }
}

// typed toJSON
try {
  console.log(JSON.stringify({ b: new Bad() }));
} catch (e) {
  console.log("1", (e).name, (e).message);
}
// through any
const x = { p: 1, b: new Bad() };
try {
  console.log(JSON.stringify(x));
} catch (e) {
  console.log("2", e instanceof RangeError, (e).message);
}
const lit = {
  keep: 1,
  get bad() {
    throw new Error("x");
  },
};
try {
  console.log(JSON.stringify(lit));
} catch (e) {
  console.log("3", (e).message);
}
// circular typed
const n = new Node1("n");
n.next = n;
try {
  console.log(JSON.stringify(n));
} catch (e) {
  console.log("4", e instanceof TypeError, (e).message.split("\n")[0]);
}
// circular any
const arr = [1];
arr.push(arr);
try {
  console.log(JSON.stringify(arr));
} catch (e) {
  console.log("5", e instanceof TypeError, (e).message.split("\n")[0]);
}
try {
  console.log(JSON.stringify({ z: BigInt(5) }));
} catch (e) {
  console.log("6", (e).message);
}

function safe(v) {
  try {
    JSON.stringify(v);
    return true;
  } catch {
    return false;
  }
}

console.log(safe(arr), safe({ a: 1 }), safe(new Bad()), safe(n));
// the writers work after an error
console.log(JSON.stringify([1, { a: [2] }]), JSON.stringify(new Node1("q")));

// nested: a toJSON that catches its own stringify's error
class Outer {
  k = 1;
  toJSON() {
    try {
      return JSON.stringify(arr);
    } catch (e) {
      return "inner " + (e).name;
    }
  }
}

console.log(JSON.stringify({ o: new Outer(), after: [1, 2] }));
// spaced, keys, replacer
try {
  console.log(JSON.stringify(x, null, 2));
} catch (e) {
  console.log("7", (e).message);
}
try {
  console.log(JSON.stringify(x, ["b"]));
} catch (e) {
  console.log("8", (e).message);
}
console.log(JSON.stringify(x, ["p"]));
try {
  console.log(JSON.stringify(x, (k, v) => v));
} catch (e) {
  console.log("9", (e).message);
}
try {
  console.log(JSON.stringify({ b: new Bad() }, (k, v) => v));
} catch (e) {
  console.log("10", (e).message);
}

// a try that also throws another error
function parse(s) {
  try {
    const v = JSON.parse(s);
    return JSON.stringify([v, arr]);
  } catch (e) {
    return "11 " + (e instanceof SyntaxError) + " " + (e).name;
  }
}

console.log(parse("[1]"));

function argThrows() {
  if (Date.now() > 5) {
    throw new Error("arg");
  }
  return 1;
}

function args() {
  return JSON.stringify(argThrows());
}

function texts() {
  return `${argThrows()}` + String(argThrows());
}

try {
  console.log(args());
} catch (e) {
  console.log("f", String(e));
}
try {
  console.log(texts());
} catch (e) {
  console.log("g", String(e));
}

function concats() {
  return "a".concat(argThrows());
}

try {
  console.log(concats());
} catch (e) {
  console.log("c", String(e));
}

class Pt {
  a = 1;
  toJSON() {
    throw new Error("p");
  }
}

function anyArg() {
  const p = new Pt();
  try {
    return JSON.stringify(p);
  } catch (e) {
    return String(e) + p.a;
  }
}

console.log(anyArg());

function anyArg2() {
  const p = { v: new Pt() };
  let s = "";
  try {
    s = JSON.stringify(p);
  } catch (e) {
    s = String(e);
  }
  return s + p.v.a;
}

console.log(anyArg2());
const pts = [new Pt()];
try {
  console.log(JSON.stringify({ pts }));
} catch (e) {
  console.log(String(e), pts.length);
}
try {
  console.log(JSON.stringify([lit, lit], null, 1));
} catch (e) {
  console.log((e).message);
}
try {
  console.log(JSON.stringify(lit, ["bad"]));
} catch (e) {
  console.log((e).message);
}

try {
  console.log(JSON.stringify({ q: lit }, (k, v) => v));
} catch (e) {
  console.log(String(e));
}
// a proxy's trap
const tp = new Proxy({ a: 1 }, {
  get(t, k) {
    if (k === "a") {
      throw new Error("trap");
    }
    return t[k];
  },
});
try {
  console.log(JSON.stringify({ tp }));
} catch (e) {
  console.log(String(e));
}
// many siblings after an error: no code of theirs runs
let ran = 0;

class Counted {
  toJSON() {
    ran++;
    if (ran > 1) {
      throw new Error("second");
    }
    return 1;
  }
}

try {
  console.log(JSON.stringify([new Counted(), new Counted(), new Counted()]));
} catch (e) {
  console.log(String(e), ran);
}

// a densely linked graph stops at once
class G {
  links = [];
}

const gs = [];
for (let i = 0; i < 12; i++) {
  gs.push(new G());
}
for (const a of gs) {
  for (const b of gs) {
    a.links.push(b);
  }
}
try {
  console.log(JSON.stringify(gs));
} catch (e) {
  console.log((e).name);
}
console.log(JSON.stringify([1, { a: [{ b: new Node1("end") }] }]));

// What the catch gets is the object the program threw, from each kind of code a write runs.
const kept = new Error("kept");
class KeptJson {
  toJSON() {
    throw kept;
  }
}
class OwnErr {
  tag = "own";
}
const own = new OwnErr();
class OwnJson {
  toJSON() {
    throw own;
  }
}
try {
  JSON.stringify({ a: new KeptJson() });
} catch (e) {
  console.log("toJSON", e === kept);
}
try {
  const v = { a: new KeptJson() };
  JSON.stringify(v);
} catch (e) {
  console.log("any", e === kept);
}
try {
  JSON.stringify([new OwnJson()]);
} catch (e) {
  console.log("class", e === own);
  own.tag = "changed";
  console.log(e.tag);
}
const getterThrows = {
  get a() {
    throw kept;
  },
};
try {
  JSON.stringify(getterThrows);
} catch (e) {
  console.log("getter", e === kept);
}
const trapThrows = new Proxy({ a: 1 }, {
  get(_t, _k) {
    throw kept;
  },
});
try {
  JSON.stringify(trapThrows);
} catch (e) {
  console.log("trap", e === kept);
}
