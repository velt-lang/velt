// What a proxy's traps throw while a typed record operation reads the whole record reaches the
// `catch` around it (#5424): `Object.values` / `entries` / `keys`, `for...in`, spreads, rest,
// `Object.assign`, `Reflect.ownKeys` and `JSON.stringify`.

const log = [];
let fail = "";

function hit(what) {
  log.push(what);
  if (fail !== "" && what.startsWith(fail)) {
    throw new Error("trap " + what);
  }
}

const p = new Proxy({ a: 1, b: 2 }, {
  get(t, k) {
    hit("get " + String(k));
    return t[k];
  },
  set(t, k, v) {
    hit("set " + String(k));
    t[k] = v;
    return true;
  },
  ownKeys(t) {
    hit("ownKeys");
    return Reflect.ownKeys(t);
  },
  getOwnPropertyDescriptor(t, k) {
    hit("descriptor " + String(k));
    return Reflect.getOwnPropertyDescriptor(t, k);
  },
});
const r = p;

function values(x) {
  try {
    return Object.values(x).join();
  } catch (e) {
    return "caught " + (e).message;
  }
}

function entries(x) {
  let s = "";
  for (const [k, v] of Object.entries(x)) {
    s += k + v;
  }
  return s;
}

function keys(x) {
  return Object.keys(x).join();
}

function forIn(x) {
  let s = "";
  for (const k in x) {
    s += k;
  }
  return s;
}

function forInCalls(x) {
  let s = "";
  for (const k in x) {
    s += String(x[k]);
  }
  return s;
}

function spread(x) {
  const c = { z: 0, ...x };
  return Object.keys(c).join() + Object.values(c).join();
}

function spreadMaybe(x) {
  const c = { ...x };
  return Object.keys(c).join();
}

function spreadOther(x) {
  const c = { ...x, s: "s" };
  return Object.values(c).join();
}

function rest(x) {
  const { a, ...others } = x;
  return String(a) + Object.keys(others).join();
}

function assignFrom(x) {
  const c = { z: 0 };
  Object.assign(c, x);
  return Object.keys(c).join();
}

function json(x) {
  try {
    return JSON.stringify(x);
  } catch (e) {
    return "caught " + (e).message;
  }
}

function own(x) {
  return Reflect.ownKeys(x).length.toString();
}

function each(name, at) {
  fail = at;
  try {
    switch (name) {
      case "values":
        return values(r);
      case "entries":
        return entries(r);
      case "keys":
        return keys(r);
      case "forIn":
        return forIn(r);
      case "forInCalls":
        return forInCalls(r);
      case "spread":
        return spread(r);
      case "spreadMaybe":
        return spreadMaybe(r) + spreadMaybe(null);
      case "spreadOther":
        return spreadOther(r);
      case "rest":
        return rest(r);
      case "assignFrom":
        return assignFrom(r);
      case "own":
        return own(r);
      default:
        return json(r);
    }
  } catch (e) {
    return "caught " + (e).message;
  } finally {
    fail = "";
  }
}

const plain = { a: 1, b: 2 };
console.log(values(plain), entries(plain), keys(plain), forIn(plain), forInCalls(plain));
console.log(spread(plain), spreadMaybe(plain), spreadOther(plain), rest(plain), assignFrom(plain));
console.log(own(plain), json(plain));
for (const name of ["values", "entries", "keys", "forIn", "forInCalls", "spread", "spreadMaybe"]) {
  for (const at of ["", "ownKeys", "descriptor b", "get b"]) {
    console.log(name, at, each(name, at));
  }
}
for (const name of ["spreadOther", "rest", "assignFrom", "own", "json"]) {
  for (const at of ["", "ownKeys", "descriptor b", "get b"]) {
    console.log(name, at, each(name, at));
  }
}

// Into a proxy: each key read, then written.
fail = "set b";
log.length = 0;
try {
  Object.assign(r, plain);
} catch (e) {
  console.log("assign", (e).message, log.join());
}
fail = "";
log.length = 0;
Object.assign(r, { c: 3 });
console.log(log.join(), p.c);

// The keys in the order the `ownKeys` trap lists them, array indices too.
const listed = new Proxy({ "1": 1, b: 2 }, {
  ownKeys(t) {
    return ["b", "1"];
  },
});
console.log(JSON.stringify(listed), JSON.stringify({ in: listed }));
console.log(Object.keys(listed).join(), entries(listed));

// A replacer walks what the traps give, and what they throw reaches the `catch`.
function replaced(x) {
  try {
    return JSON.stringify(x, (key, v) => (key === "a" ? undefined : v));
  } catch (e) {
    return "caught " + (e).message;
  }
}

for (const at of ["", "ownKeys", "get b"]) {
  fail = at;
  console.log("replaced", at, replaced({ a: 1, b: 2 }), replaced(r));
}
fail = "";
