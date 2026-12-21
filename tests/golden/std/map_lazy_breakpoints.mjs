// Node twin of map_lazy_breakpoints.velt.

function keysOf(m) {
  const out = [];
  m.forEach((_v, k) => {
    out.push(k);
  });
  return out.join(",");
}

const empty = new Map();
const none = new Map([]);
console.log("empty", empty.size, empty.get("a"), empty.has("a"), empty.delete("a"), none.size);
console.log("empty walk", [...empty.keys()].length, [...empty.entries()].length, keysOf(empty));
for (const [k, v] of empty) {
  console.log("never", k, v);
}
empty.clear();
console.log("empty cleared", empty.size, JSON.stringify([...empty]));
const copied = new Map(empty);
copied.set("x", 1);
console.log("copy of empty", copied.size, empty.size, keysOf(copied));
const cloned = structuredClone(empty);
cloned.set("y", 2);
console.log("clone of empty", cloned.size, cloned.get("y"), empty.size);

const m = new Map();
for (let i = 0; i < 20; i++) {
  m.set(`k${i}`, i);
}
for (let i = 0; i < 20; i++) {
  m.delete(`k${i}`);
}
console.log("drained", m.size, m.get("k3"), keysOf(m));
m.set("back", 1);
m.set("again", 2);
console.log("refilled", m.size, keysOf(m), m.get("back"));
m.clear();
m.set("after-clear", 3);
console.log("after clear", m.size, keysOf(m));

const pop = new Map([["a", 1], ["b", 2], ["c", 3]]);
const popSeen = [];
for (const [k] of pop) {
  popSeen.push(k);
  if (k == "a") {
    pop.delete("c");
    pop.set("d", 4);
  }
}
console.log("pop during loop", popSeen.join(","), keysOf(pop));

const big = new Map();
for (let i = 0; i < 40; i++) {
  big.set(`e${i}`, i);
}
const bigSeen = [];
for (const [, v] of big) {
  bigSeen.push(v);
  if (v == 5) {
    for (let i = 6; i < 36; i++) {
      big.delete(`e${i}`);
    }
    big.set("late", 100);
  }
}
console.log("compact during loop", bigSeen.join(","), big.size);

const cl = new Map([["p", 1], ["q", 2]]);
const clSeen = [];
for (const [k] of cl) {
  clSeen.push(k);
  if (k == "p") {
    cl.clear();
    cl.set("r", 3);
  }
}
console.log("clear during loop", clSeen.join(","), keysOf(cl));

const held = new Map([["h1", 1], ["h2", 2]]);
const it = held.keys();
console.log("held first", it.next().value);
held.delete("h1");
held.delete("h2");
held.set("h3", 3);
console.log("held rest", it.next().value, it.next().done);

const nulls = new Map();
for (let i = 0; i < 12; i++) {
  nulls.set(`n${i}`, i % 2 == 0 ? null : i);
}
for (let i = 0; i < 12; i += 3) {
  nulls.delete(`n${i}`);
}
const nullSeen = [];
for (const [k, v] of nulls) {
  nullSeen.push(`${k}=${v}`);
}
console.log("nulls", nulls.size, nullSeen.join(","));

const behind = new Map();
for (let i = 0; i < 40; i++) {
  behind.set(`b${i}`, i);
}
const behindSeen = [];
for (const [k, v] of behind) {
  behindSeen.push(k);
  if (v == 30) {
    for (let i = 0; i < 21; i++) {
      behind.delete(`b${i}`);
    }
    behind.delete("b39");
    behind.set("x", 99);
  }
}
console.log("compact behind loop", behindSeen.join(","), behind.size);

const bare = Object.create(null);
console.log("bare", Object.keys(bare).length, JSON.stringify(bare), "a" in bare);
const filled = Object.create(null);
filled.a = 1;
filled.b = 2;
const spread = { ...filled, c: 3 };
const spreadEmpty = { ...bare };
spreadEmpty.z = 26;
console.log("spread", JSON.stringify(spread), JSON.stringify(spreadEmpty), Object.keys(bare).length);
