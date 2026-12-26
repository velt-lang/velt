// Node twin of array_trap_equal_value.velt: prints its .out.

// Every write of an element of a proxied array runs its `set` trap once, also when the element is
// given the value it has (#6772).

function traps(first) {
  return new Proxy(first, {
    set(t, k, v) {
      console.log("set", k, v);
      t[k] = v;
      return true;
    },
  });
}

function strings() {
  const s = traps(["a"]);
  s[0] = "b";
  s[0] = "b";
  s[0] += "";
  s[0] = s[0];
}

function numbers() {
  const n = traps([1]);
  n[0] = 1;
  n[0] = 0;
  n[0] = 0;
  n[0] = -0;
  n[0] = -0;
  n[0] *= 1;
}

function nans() {
  const n = traps([NaN]);
  n[0] = NaN;
  n[0] = NaN;
}

function bools() {
  const b = traps([true]);
  b[0] = true;
  b[0] = true;
}

function maybe() {
  const m = traps([null]);
  m[0] = null;
  m[0] = "a";
  m[0] = "a";
  m[0] = null;
}

function undef() {
  const m = traps([undefined]);
  m[0] = undefined;
  m[0] = "a";
  m[0] = undefined;
  m[0] = undefined;
}

function mixed() {
  const m = traps([1]);
  m[0] = 1;
  m[0] = "1";
  m[0] = "1";
  m[0] = 0;
  m[0] = 0;
  m[0] = -0;
}

function objects() {
  const p = { x: 1 };
  const o = traps([p]);
  o[0] = p;
  o[0] = p;
  o[0].x = 2;
  o[0] = o[0];
}

function arrays() {
  const p = [1];
  const o = traps([p]);
  o[0] = p;
  o[0][0] = 2;
  o[0].push(3);
}

function compound() {
  const n = traps([1]);
  n[0] += 1;
  n[0]++;
  n[0] *= 0;
  n[0] -= 0;
}

function nested() {
  const o = traps([[1]]);
  o[0][0] += 1;
  o[0][0] = 2;
  console.log(o[0][0]);
}

function anys() {
  const a = traps(["a"]);
  a[0] = "a";
  a[0] = "a";
}

function swap() {
  const s = traps(["a", "a"]);
  [s[0], s[1]] = [s[1], s[0]];
}

function fns() {
  const f = ()=> 1;
  const o = traps([f]);
  o[0] = f;
  o[0] = f;
}

const all = [
  ["strings", strings],
  ["numbers", numbers],
  ["nans", nans],
  ["bools", bools],
  ["maybe", maybe],
  ["undef", undef],
  ["mixed", mixed],
  ["objects", objects],
  ["arrays", arrays],
  ["compound", compound],
  ["nested", nested],
  ["anys", anys],
  ["swap", swap],
  ["fns", fns],
];
for (const [name, f] of all) {
  console.log("--", name);
  f();
}

// A write into an element is not one over it: the original's own object stays, extra keys too.
const raw = [{ x: 1, extra: "k" }, { x: 2 }];
const own = raw[0];
const view = raw;
view[0] = view[0];
view[0].x = 5;
[view[0], view[1]] = [view[1], view[0]];
console.log(raw[1] === own, raw);
const zeros = [-0, 0];
const z = zeros;
z[0] = z[0];
[z[0], z[1]] = [z[1], z[0]];
console.log(zeros);
