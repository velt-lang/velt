// Node twin of union_literal_members.velt: the same program with its types removed.

function pick(b) {
  const v = b;
  console.log(v, v === "b", v === "a");
}
pick("b");
pick("zz");
pick(undefined);

const q = ["b"];
const qa = q;
const g = qa;
const h = g[0];
console.log(h, h === "b");

function viaString(s) {
  const v = s;
  console.log(v, v === "b", v === "a", v !== "b");
}
viaString("b");
viaString("q");

function viaNullable(s) {
  const v = s;
  console.log(v, v === "b");
}
viaNullable("b");
viaNullable(undefined);

function param(v) {
  switch (v) {
    case "b":
      return "B";
    case "a":
      return "A";
    default:
      return "other";
  }
}
const s = ["b", "a", "c"][0];
const s2 = ["b", "a", "c"][1];
console.log(param(s), param(s2), param("c"));

function narrowed(v) {
  if (v === "b") {
    const w = v;
    return "is " + w;
  }
  return "not b: " + v;
}
console.log(narrowed(s), narrowed("x"));

const arr = [s, "a", "z"];
console.log(arr[0] === "b", arr.includes("b"), arr.indexOf("b"), arr.indexOf("z"));

function pickNoUndef(b) {
  const v = b;
  console.log(v, v === "b", v === "a");
}
pickNoUndef("b");
pickNoUndef("zz");

function pickNum(b) {
  const v = b;
  console.log(v, v === 2, v === 1);
}
pickNum(2);
pickNum(7);

function pickNull(b) {
  const v = b;
  console.log(v, v === "b", v === null);
}
pickNull("b");
pickNull(null);

function pickBool(b) {
  const v = b;
  console.log(v, v === true, v === "x");
}
pickBool(true);
pickBool(false);
pickBool("x");

function viaBool(t) {
  const v = t;
  console.log(v, v === true, v === false);
}
viaBool(true);
viaBool(false);

function pickMixed(b) {
  const v = b;
  console.log(v, v === "a", v === 3);
}
pickMixed("a");
pickMixed(3);
pickMixed(4);

const t = ["x", 2];
const r = t;
for (const e of r) console.log(e, typeof e);

const b = ["a", "s"];
const view = b;
console.log(view[0], view[1]);

function wrap(x) {
  return [x];
}
const ws = wrap(s2);
console.log(ws[0] === "a");

async function later(x) {
  const v = x;
  return v === "b";
}
later(s).then((b) => console.log("async", b));
