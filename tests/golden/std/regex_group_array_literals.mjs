// The Node twin of tests/golden/std/regex_group_array_literals.velt; its .out is what Node 22 prints.
for (const m of "x".matchAll(/(a)|x/g)) {
  const [taken] = [m[1]];
  console.log("lit", taken === undefined, taken ?? "none");
  const [x, y] = [m[0], m[1]];
  console.log("two", x, y === undefined, y);
  let [p, q] = [m[0], m[1]];
  console.log("let", p, q === undefined);
  [p, q] = [m[1], m[0]];
  console.log("assign", p === undefined, q === undefined);
  [p, q] = [q, p];
  console.log("swap", p === undefined, q === undefined);
  const [d = "d"] = [m[1]];
  console.log("default", d);
  const [, ...r] = [m[0], m[1]];
  console.log("rest", r[0] === undefined, r.length);
  const [[n], z] = [[m[1]], m[0]];
  console.log("nested", n === undefined, z);
  const { a: [k] } = { a: [m[1]] };
  console.log("in object", k === undefined);
  const [{ v }] = [{ v: m[1] }];
  console.log("object in", v === undefined);
  const { w } = { w: m[1] };
  console.log("obj", w === undefined);
  const { w: w2 = "d" } = { w: m[1] };
  console.log("obj default", w2);
  const [t1] = [true ? m[1] : "z"];
  console.log("cond", t1 === undefined);
  const g = m[1];
  const [t2] = [g];
  console.log("from const", t2 === undefined);
  const [t3] = [m.at(1)];
  console.log("at", t3 === undefined);
  const [t4] = [m[1] ?? m[1]];
  console.log("chain", t4 === undefined);
  const [t5] = [m[1]]         ;
  console.log("as const", t5 === undefined);
  for (const [f] of [[m[1]]]) {
    console.log("for of", f === undefined);
  }
  const h = ([c]) => c === undefined;
  console.log("param", h([m[1]]));
  let s1;
  [s1] = [m[1]];
  console.log("let later", s1 === undefined);
  const o = { f: ""                         };
  [o.f] = [m[1]];
  console.log("field", o.f === undefined);
  const [c1, c2] = [m[1], 5];
  console.log("mixed", c1 === undefined, c2);
  const [e1] = [...[m[1]]];
  console.log("spread", e1 === undefined);
}
const mm = /(\d)|(x)/.exec("x") ;
const [g1, g2] = [mm[1], mm[2]];
console.log("exec", g1 === undefined, g1 ?? g2, typeof g1);
const f1 = () => {
  const [i, j] = [mm[1], mm[2]];
  return () => [i === undefined, j];
};
console.log("closure", f1()());
const [b1] = [/(?<yy>\d)|x/.exec("x") .groups .yy];
console.log("named", b1 === undefined);
const [i1] = ["ab"[5]];
console.log("index", i1 === undefined);
const [i2, i3] = ["ab"[0], "ab"[5]];
console.log("index two", i2, i3 === undefined);
const [u1] = [mm[1]];
const len         = u1 === undefined ? 0 : u1.length;
console.log("len", len);
const [d1 = 5] = [mm[1]];
console.log("other default", d1);
const [d2 = mm[1]] = [mm[1]];
console.log("missing default", d2 === undefined);
const [d3 = "d", d4 = "e"] = [mm[1], mm[2]];
console.log("two defaults", d3, d4);
const [d5 = "d"] = ["ab"[5]];
console.log("index default", d5);
const [d6 = "d"] = ["ab"[1]];
console.log("index there", d6);
let e2 = "a";
let e3 = "b";
[e2 = "q", e3 = "r"] = [mm[1], mm[2]];
console.log("assigned default", e2, e3);
let calls = 0;
const dflt = () => {
  calls++;
  return "called";
};
const [e4 = dflt(), e5 = dflt()] = [mm[1], mm[2]];
console.log("once", e4, e5, calls);
const need = (s) => s.length;
const [n1, n2] = [mm[2], mm[0]];
console.log("as texts", need(n1) + need(n2), n1.toUpperCase(), `${n1}${n2}`);
const empty = /()(a)?/.exec("b") ;
const [q1, q2] = [empty[1], empty[2]];
console.log(
  "empty",
  q1 === undefined,
  q2 === undefined,
  q1 ?? "n",
  q2 ?? "n",
  JSON.stringify([q1, q2]),
  JSON.stringify({ q1, q2 }),
);
if (q2) {
  console.log("no");
} else {
  console.log("falsy", typeof q2, `${q2}`);
}
const [w1, [w2, w3 = "z"]] = [mm[1], [mm[1], mm[1]]];
console.log("deep", w1, w2, w3);
var [va] = [mm[1]];
console.log("var", va === undefined);

function early(s) {
  const r = /(\d+)|(\w+)/.exec(s) ;
  const [num, id] = [r[1], r[2]];
  if (num !== undefined) {
    return "number " + num;
  }
  return "name " + id;
}

console.log(early("12"), early("ab"));
{
  let d = "d";
  [d = "z"] = [mm[1]];
  console.log("default", d);
  let h = "h";
  [h = "z"] = ["ab"[5]];
  console.log("index default", h);
  let [i, j] = [mm[0], mm[2]];
  i = mm[1];
  console.log("let then", i === undefined, j);
}
