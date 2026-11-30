// The Node twin of tests/golden/lang/json_never_member.velt (the same program without its types).
const raw = { tag: "t", n: undefined };
const w = raw;
console.log(JSON.stringify(w));
console.log(JSON.stringify([w, w]));
console.log(JSON.stringify(w, null, 2));
const o = { w: raw, k: 2 };
console.log(JSON.stringify(o));
const rawBox = { tag: "b", v: undefined };
console.log(JSON.stringify(rawBox));
const held = w;
console.log(JSON.stringify(held), JSON.stringify([held]));
console.log(JSON.stringify({ ...w }));

const rawZ = { tag: "z", v: null, n: undefined };
const z = rawZ;
const heldZ = z;
console.log(JSON.stringify(z), JSON.stringify(heldZ));
