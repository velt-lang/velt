// `Map`'s and `Set`'s `keys()`, `values()` and `entries()` return iterators that walk the
// collection live, as Node's do (#3842): what is added before they reach it is visited, what is
// deleted is not, and once done they stay done. They are their own iterators and have no
// `return()`, so a loop left early leaves them where they were. `String` writes their tag and
// `console.log` shows what they have left. A loop over a call of one of them calls a subclass's
// override, as Node does.

function live() {
  const m = new Map([
    [1, "a"],
    [2, "b"],
    [3, "c"],
  ]);
  const k = m.keys();
  console.log(k.next().value);
  m.set(4, "d");
  m.delete(2);
  console.log([...k].join(","), k.next().done);
  m.set(5, "e");
  console.log(k.next().done);

  const v = m.values();
  const seen = [];
  for (const x of v) {
    seen.push(x);
    if (x == "a") {
      m.delete(3);
      m.set(6, "f");
    }
  }
  console.log(seen.join(","));

  const e = m.entries();
  m.clear();
  m.set(7, "g");
  console.log(Array.from(e).join(";"));

  const whole = m[Symbol.iterator]();
  m.set(8, "h");
  const first = whole.next();
  m.set(9, "i");
  console.log(first.value, whole.next().value, whole.next().value, whole.next().done);

  const s = new Set(["x", "y"]);
  const sv = s.values();
  s.add("z");
  s.delete("y");
  console.log([...sv].join(","));
  const se = s.entries();
  s.add("w");
  console.log([...se].join(";"), [...s.keys()].join(","));
}

function protocol() {
  const m = new Map([
    ["a", 1],
    ["b", 2],
    ["c", 3],
  ]);
  const k = m.keys();
  console.log(k[Symbol.iterator]() === k, m.values() === m.values());
  for (const x of k) {
    console.log("first", x);
    break;
  }
  console.log("then", k.next().value);
  const [p, q] = m.values();
  console.log(p, q);
  const s = new Set([1, 2, 3]);
  const sv = s.values();
  console.log(sv[Symbol.iterator]() === sv);
  for (const x of sv) {
    console.log("first", x);
    break;
  }
  console.log("rest", [...sv].join(","), sv.next().done);
  const e = m.entries();
  e.next();
  e.next();
  e.next();
  const end = e.next().done;
  m.set("d", 4);
  console.log("done", end, e.next().done);
}

function tags() {
  const m = new Map([["a", 1]]);
  const s = new Set([1]);
  console.log(String(m.keys()), `${m.entries()}`, m.values().toString());
  console.log(String(s.values()), `${s.entries()}`, s.keys().toString());
  console.log(Object.prototype.toString.call(m.keys()), Object.prototype.toString.call(s.values()));
}

function shown() {
  const m = new Map([
    [1, "a"],
    [2, "b"],
  ]);
  const s = new Set(["x", "y"]);
  console.log(m.keys(), m.values(), m.entries());
  console.log(s.values(), s.entries(), s.keys());
  const k = m.keys();
  k.next();
  console.log(k);
  k.next();
  k.next();
  console.log(k, new Map().values(), new Set().entries());
  console.log({ a: { b: { c: m.keys() } } }, [m.keys()]);
  const long = new Set();
  for (let i = 0; i < 5; i++) {
    long.add(`a longer element number ${i}`);
  }
  console.log(long.values());
}

function conversions() {
  const m = new Map([
    ["a", 1],
    ["b", 2],
  ]);
  const keys = new Set(m.keys());
  const copy = new Map(m.entries());
  copy.set("c", 3);
  console.log(keys.size, copy.size, m.size, JSON.stringify(Object.fromEntries(m.entries())));
  console.log(Array.from(m.values(), (x) => x * 10).join(","), [...m.entries()].length);
  const s = new Set([3, 1]);
  console.log(Array.from(s.entries()).join(";"), new Set(s.values()).size);
  const pick = (e, i) => `${e[0]}${i}`;
  const [first] = m;
  const which = m.size > 1 ? m : copy;
  const seen = [];
  for (const [k, v] of which) {
    seen.push(k + v);
    if (k == "a") {
      m.set("z", 26);
    }
  }
  console.log(Array.from(m, pick).join(","), first[0], first[1], seen.join(","));
}

let calls = [];

class LoggingMap extends Map {
  keys() {
    calls.push("keys");
    return super.keys();
  }
  values() {
    calls.push("values");
    return super.values();
  }
}

class LoggingSet extends Set {
  values() {
    calls.push("values");
    return super.values();
  }
}

function overrides() {
  const m = new LoggingMap();
  m.set("a", 1);
  const ks = [];
  for (const k of m.keys()) {
    ks.push(k);
  }
  let total = 0;
  for (const v of m.values()) {
    total += v;
  }
  const s = new LoggingSet();
  s.add(5);
  for (const x of s.values()) {
    total += x;
  }
  // Iterating the set itself calls `[Symbol.iterator]`, which is not `values` overridden.
  for (const x of s) {
    total += x;
  }
  console.log(ks.join(","), total, calls.join(" "));
}

function dynamic() {
  const m = new Map([
    ["a", "x"],
    ["b", "y"],
  ]);
  const a = m;
  const it = a.keys();
  const r = it.next();
  m.set("c", "z");
  console.log(r.value, r.done, it.next().value, it.next().value, it.next().done);
}

live();
protocol();
tags();
shown();
conversions();
overrides();
dynamic();
