// A `const` read from an object keeps its value when the object is written through a second name
// that was bound before it (from a call, a closure, a module variable, across `await` and `yield`), as in Node. Each form has a type of its own: one object printed whole
// or returned makes the objects of its type counted, which hides the case.
let made = 0;
const text = (s) => `${s} ${"-".repeat(20)} ${made++}`;
let held = [];
// Fills memory given back too early.
const churn = () => {
  held = [];
  for (let i = 0; i < 12; i++) {
    held.push(text("c"));
  }
};
const c = (b) => b;

                                                                             

class GetterHolder {
  t = { v: text("a"), l: [text("a")], o: { q: text("a") }, getterId: 1 };
  get g() {
    return this.t;
  }
  getter() {
    const t = this.g;
    const v = this.t.v;
    const l = this.t.l;
    const o = this.t.o;
    t.v = text("new");
    t.l = [text("new")];
    t.o = { q: text("new") };
    churn();
    console.log("getter", v, l.join(), o.q);
  }
}

new GetterHolder().getter();

                                                                         

class CallHolder {
  t = { v: text("a"), l: [text("a")], o: { q: text("a") }, callId: 1 };
  g() {
    return this.t;
  }
  call() {
    const t = this.g();
    const v = this.t.v;
    const l = this.t.l;
    const o = this.t.o;
    t.v = text("new");
    t.l = [text("new")];
    t.o = { q: text("new") };
    churn();
    console.log("call", v, l.join(), o.q);
  }
}

new CallHolder().call();

                                                                       

function retOf(xs) {
  return xs[0];
}

function ret(xs) {
  const w = retOf(xs);
  const v = xs[0].v;
  const l = xs[0].l;
  const o = xs[0].o;
  w.v = text("new");
  w.l = [text("new")];
  w.o = { q: text("new") };
  churn();
  console.log("ret", v, l.join(), o.q);
}

ret([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, retId: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, retId: 1 },
]);

                                                                         

function find(xs) {
  const w = xs.find((x) => x.v.length > 0);
  const v = xs[0].v;
  const l = xs[0].l;
  const o = xs[0].o;
  w.v = text("new");
  w.l = [text("new")];
  w.o = { q: text("new") };
  churn();
  console.log("find", v, l.join(), o.q);
}

find([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, findId: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, findId: 1 },
]);

                                                                         

function mapv(mp) {
  const w = mp.get("k");
  const v = mp.get("k") .v;
  const l = mp.get("k") .l;
  const o = mp.get("k") .o;
  w.v = text("new");
  w.l = [text("new")];
  w.o = { q: text("new") };
  churn();
  console.log("mapv", v, l.join(), o.q);
}

mapv(
  new Map ([["k", { v: text("a"), l: [text("a")], o: { q: text("a") }, mapvId: 1 }]]),
);

                                                                             

function mapfor(mp) {
  for (const [, w] of mp) {
    const v = mp.get("k") .v;
    const l = mp.get("k") .l;
    const o = mp.get("k") .o;
    w.v = text("new");
    w.l = [text("new")];
    w.o = { q: text("new") };
    churn();
    console.log("mapfor", v, l.join(), o.q);
  }
}

mapfor(
  new Map ([
    ["k", { v: text("a"), l: [text("a")], o: { q: text("a") }, mapforId: 1 }],
  ]),
);

                                                                         

function each(xs) {
  xs.forEach((w) => {
    const v = xs[0].v;
    const l = xs[0].l;
    const o = xs[0].o;
    w.v = text("new");
    w.l = [text("new")];
    w.o = { q: text("new") };
    churn();
    console.log("each", v, l.join(), o.q);
  });
}

each([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, eachId: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, eachId: 1 },
]);

                                                                           

function each2(xs) {
  const w = xs[0];
  xs.forEach((x) => {
    const v = x.v;
    const l = x.l;
    const o = x.o;
    w.v = text("new");
    w.l = [text("new")];
    w.o = { q: text("new") };
    churn();
    console.log("each2", v, l.join(), o.q);
  });
}

each2([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, each2Id: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, each2Id: 1 },
]);

                                                                       

function clo(xs) {
  const w = xs[0];
  const f = () => {
    const v = xs[0].v;
    const l = xs[0].l;
    const o = xs[0].o;
    w.v = text("new");
    w.l = [text("new")];
    w.o = { q: text("new") };
    churn();
    console.log("clo", v, l.join(), o.q);
  };
  f();
  f();
}

clo([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, cloId: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, cloId: 1 },
]);

                                                                         

function clo2(xs) {
  const w = xs[0];
  const f = () => {
    w.v = text("new");
    w.l = [text("new")];
    w.o = { q: text("new") };
  };
  const v = xs[0].v;
  const l = xs[0].l;
  const o = xs[0].o;
  f();
  churn();
  console.log("clo2", v, l.join(), o.q);
}

clo2([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, clo2Id: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, clo2Id: 1 },
]);

                                                                         

function clo3(xs) {
  const w = xs[0];
  return () => {
    const v = xs[0].v;
    const l = xs[0].l;
    const o = xs[0].o;
    w.v = text("new");
    w.l = [text("new")];
    w.o = { q: text("new") };
    churn();
    console.log("clo3", v, l.join(), o.q);
  };
}

const GClo3 = clo3([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, clo3Id: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, clo3Id: 1 },
]);
GClo3();
GClo3();

                                                                       

function* gen(xs) {
  const w = xs[0];
  const v = xs[0].v;
  const l = xs[0].l;
  const o = xs[0].o;
  yield 1;
  w.v = text("new");
  w.l = [text("new")];
  w.o = { q: text("new") };
  yield 2;
  churn();
  console.log("gen", v, l.join(), o.q);
}

for (const _ of gen([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, genId: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, genId: 1 },
])) {
  churn();
}

                                                                     

async function aw(xs) {
  const w = xs[0];
  const v = xs[0].v;
  const l = xs[0].l;
  const o = xs[0].o;
  await null;
  w.v = text("new");
  w.l = [text("new")];
  w.o = { q: text("new") };
  churn();
  await null;
  console.log("aw", v, l.join(), o.q);
}

await aw([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, awId: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, awId: 1 },
]);

                                                                       

async function aw2Set(w) {
  await null;
  w.v = text("new");
  w.l = [text("new")];
  w.o = { q: text("new") };
}

async function aw2(xs) {
  const w = xs[0];
  const v = xs[0].v;
  const l = xs[0].l;
  const o = xs[0].o;
  await aw2Set(w);
  churn();
  console.log("aw2", v, l.join(), o.q);
}

await aw2([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, aw2Id: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, aw2Id: 1 },
]);

                                                                       

const XMod = [
  { v: text("a"), l: [text("a")], o: { q: text("a") }, modId: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, modId: 1 },
];

function mod() {
  const w = XMod[0];
  const v = XMod[0].v;
  const l = XMod[0].l;
  const o = XMod[0].o;
  w.v = text("new");
  w.l = [text("new")];
  w.o = { q: text("new") };
  churn();
  console.log("mod", v, l.join(), o.q);
}

mod();

                                                                         

const XMod2 = [
  { v: text("a"), l: [text("a")], o: { q: text("a") }, mod2Id: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, mod2Id: 1 },
];
const WMod2 = XMod2[0];

function mod2() {
  const v = XMod2[0].v;
  const l = XMod2[0].l;
  const o = XMod2[0].o;
  WMod2.v = text("new");
  WMod2.l = [text("new")];
  WMod2.o = { q: text("new") };
  churn();
  console.log("mod2", v, l.join(), o.q);
}

mod2();

                                                                         
{
  const XTopb = [
    { v: text("a"), l: [text("a")], o: { q: text("a") }, topbId: 1 },
    { v: text("b"), l: [text("b")], o: { q: text("b") }, topbId: 1 },
  ];
  const w = XTopb[0];
  const v = XTopb[0].v;
  const l = XTopb[0].l;
  const o = XTopb[0].o;
  w.v = text("new");
  w.l = [text("new")];
  w.o = { q: text("new") };
  churn();
  console.log("topb", v, l.join(), o.q);
}

                                                                       

function opt(h) {
  const w = h.t;
  if (w === null || h.t === null) {
    return;
  }
  const v = h.t.v;
  const l = h.t.l;
  const o = h.t.o;
  w.v = text("new");
  w.l = [text("new")];
  w.o = { q: text("new") };
  churn();
  console.log("opt", v, l.join(), o.q);
}

opt({ t: { v: text("a"), l: [text("a")], o: { q: text("a") }, optId: 1 } });

                                                                         

function arr3(xs) {
  const r = xs[0];
  const v = xs[0][0].v;
  const l = xs[0][0].l;
  const o = xs[0][0].o;
  r[0] = { v: text("b"), l: [text("b")], o: { q: text("b") }, arr3Id: 1 };
  churn();
  console.log("arr3", v, l.join(), o.q);
}

arr3([
  [
    { v: text("a"), l: [text("a")], o: { q: text("a") }, arr3Id: 1 },
    { v: text("b"), l: [text("b")], o: { q: text("b") }, arr3Id: 1 },
  ],
]);

                                                                           

function shift(h) {
  const r = h.xs;
  const v = h.xs[0].v;
  const l = h.xs[0].l;
  const o = h.xs[0].o;
  r.shift();
  churn();
  console.log("shift", v, l.join(), o.q);
}

shift({
  xs: [
    { v: text("a"), l: [text("a")], o: { q: text("a") }, shiftId: 1 },
    { v: text("b"), l: [text("b")], o: { q: text("b") }, shiftId: 1 },
  ],
});

                                                                             

function splice(h) {
  const r = h.xs;
  const v = h.xs[0].v;
  const l = h.xs[0].l;
  const o = h.xs[0].o;
  r.splice(0, 2);
  churn();
  console.log("splice", v, l.join(), o.q);
}

splice({
  xs: [
    { v: text("a"), l: [text("a")], o: { q: text("a") }, spliceId: 1 },
    { v: text("b"), l: [text("b")], o: { q: text("b") }, spliceId: 1 },
  ],
});

                                                                       

function len(h) {
  const r = h.xs;
  const v = h.xs[0].v;
  const l = h.xs[0].l;
  const o = h.xs[0].o;
  r.length = 0;
  churn();
  console.log("len", v, l.join(), o.q);
}

len({
  xs: [
    { v: text("a"), l: [text("a")], o: { q: text("a") }, lenId: 1 },
    { v: text("b"), l: [text("b")], o: { q: text("b") }, lenId: 1 },
  ],
});

                                                                         

function push(h) {
  const r = h.xs;
  const v = h.xs[0].v;
  const l = h.xs[0].l;
  const o = h.xs[0].o;
  for (let i = 0; i < 40; i++) {
    r.push({ v: text("b"), l: [text("b")], o: { q: text("b") }, pushId: 1 });
  }
  churn();
  console.log("push", v, l.join(), o.q);
}

push({
  xs: [
    { v: text("a"), l: [text("a")], o: { q: text("a") }, pushId: 1 },
    { v: text("b"), l: [text("b")], o: { q: text("b") }, pushId: 1 },
  ],
});

                                                                       

function del(h) {
  const r = h.r;
  const v = h.r["a"].v;
  const l = h.r["a"].l;
  const o = h.r["a"].o;
  delete r["a"];
  churn();
  console.log("del", v, l.join(), o.q);
}

del({ r: { a: { v: text("a"), l: [text("a")], o: { q: text("a") }, delId: 1 } } });

                                                                               

class RevAll2Holder {
  t = { v: text("a"), l: [text("a")], o: { q: text("a") }, revAll2Id: 1 };
  revAll2() {
    const t = this.t;
    const v = this.t.v;
    const l = this.t.l;
    const o = this.t.o;
    t.v = text("new");
    t.l = [text("new")];
    t.o = { q: text("new") };
    this.t = { v: text("b"), l: [text("b")], o: { q: text("b") }, revAll2Id: 1 };
    churn();
    console.log("revAll2", v, l.join(), o.q);
  }
}

new RevAll2Holder().revAll2();
