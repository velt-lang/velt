// A `const` read from an object keeps its value when the object is written through a second name
// that was bound before it, as in Node. Each form has a type of its own: one object printed whole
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

                                                                           

function param(xs) {
  const w = xs[0];
  const v = xs[0].v;
  const l = xs[0].l;
  const o = xs[0].o;
  w.v = text("new");
  w.l = [text("new")];
  w.o = { q: text("new") };
  churn();
  console.log("param", v, l.join(), o.q);
}

param([{ v: text("a"), l: [text("a")], o: { q: text("a") }, paramId: 1 }]);

                                                                               

function inLocal() {
  const xs = [{ v: text("a"), l: [text("a")], o: { q: text("a") }, inLocalId: 1 }];
  const w = xs[0];
  const v = xs[0].v;
  const l = xs[0].l;
  const o = xs[0].o;
  w.v = text("new");
  w.l = [text("new")];
  w.o = { q: text("new") };
  churn();
  console.log("inLocal", v, l.join(), o.q);
}

inLocal();

                                                                             

class InThisHolder {
  t = { v: text("a"), l: [text("a")], o: { q: text("a") }, inThisId: 1 };
  go() {
    const w = this.t;
    const v = this.t.v;
    const l = this.t.l;
    const o = this.t.o;
    w.v = text("new");
    w.l = [text("new")];
    w.o = { q: text("new") };
    churn();
    console.log("inThis", v, l.join(), o.q);
  }
}

new InThisHolder().go();

                                                                                     

function nameOfName(h) {
  const w0 = h.t;
  const w = w0;
  const o = h.t.o;
  const l = w0.l;
  w.v = text("new");
  w.l = [text("new")];
  w.o = { q: text("new") };
  churn();
  console.log("nameOfName", l.join(), o.q);
}

nameOfName({ t: { v: text("a"), l: [text("a")], o: { q: text("a") }, nameOfNameId: 1 } });

                                                                         

function forw(xs) {
  for (const w of xs) {
    const v = xs[0].v;
    const l = xs[0].l;
    const o = xs[0].o;
    w.v = text("new");
    w.l = [text("new")];
    w.o = { q: text("new") };
    churn();
    console.log("forw", v, l.join(), o.q);
  }
}

forw([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, forwId: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, forwId: 1 },
]);

                                                                                   

function forwLocal() {
  const xs = [
    { v: text("a"), l: [text("a")], o: { q: text("a") }, forwLocalId: 1 },
    { v: text("b"), l: [text("b")], o: { q: text("b") }, forwLocalId: 1 },
  ];
  for (const w of xs) {
    const v = xs[0].v;
    const l = xs[0].l;
    const o = xs[0].o;
    w.v = text("new");
    w.l = [text("new")];
    w.o = { q: text("new") };
    churn();
    console.log("forwLocal", v, l.join(), o.q);
  }
}

forwLocal();

                                                                                 

class ForwThisHolder {
  xs = [
    { v: text("a"), l: [text("a")], o: { q: text("a") }, forwThisId: 1 },
    { v: text("b"), l: [text("b")], o: { q: text("b") }, forwThisId: 1 },
  ];
  forwThis() {
    for (const w of this.xs) {
      const v = this.xs[0].v;
      const l = this.xs[0].l;
      const o = this.xs[0].o;
      w.v = text("new");
      w.l = [text("new")];
      w.o = { q: text("new") };
      churn();
      console.log("forwThis", v, l.join(), o.q);
    }
  }
}

new ForwThisHolder().forwThis();

                                                                               

function forwPat(xs) {
  for (const w of xs) {
    const { v, l, o } = xs[0];
    w.v = text("new");
    w.l = [text("new")];
    w.o = { q: text("new") };
    churn();
    console.log("forwPat", v, l.join(), o.q);
  }
}

forwPat([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, forwPatId: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, forwPatId: 1 },
]);

                                                                                 

function patAfter(xs) {
  const w = xs[0];
  const { v, l, o } = xs[0];
  w.v = text("new");
  w.l = [text("new")];
  w.o = { q: text("new") };
  churn();
  console.log("patAfter", v, l.join(), o.q);
}

patAfter([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, patAfterId: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, patAfterId: 1 },
]);

                                                                               

class PatThisHolder {
  t = { v: text("a"), l: [text("a")], o: { q: text("a") }, patThisId: 1 };
  patThis() {
    const t = this.t;
    const { v, l, o } = this.t;
    t.v = text("new");
    t.l = [text("new")];
    t.o = { q: text("new") };
    churn();
    console.log("patThis", v, l.join(), o.q);
  }
}

new PatThisHolder().patThis();

                                                                             

function patArr(xs) {
  const w = xs[0];
  const [{ v, l, o }] = xs;
  w.v = text("new");
  w.l = [text("new")];
  w.o = { q: text("new") };
  churn();
  console.log("patArr", v, l.join(), o.q);
}

patArr([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, patArrId: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, patArrId: 1 },
]);

                                                                       

function rev(xs) {
  const w = xs[0];
  const v = w.v;
  const l = w.l;
  const o = w.o;
  xs[0].v = text("new");
  xs[0].l = [text("new")];
  xs[0].o = { q: text("new") };
  churn();
  console.log("rev", v, l.join(), o.q);
}

rev([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, revId: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, revId: 1 },
]);

                                                                               

class RevThisHolder {
  t = { v: text("a"), l: [text("a")], o: { q: text("a") }, revThisId: 1 };
  revThis() {
    const t = this.t;
    const v = t.v;
    const l = t.l;
    const o = t.o;
    this.t.v = text("new");
    this.t.l = [text("new")];
    this.t.o = { q: text("new") };
    churn();
    console.log("revThis", v, l.join(), o.q);
  }
}

new RevThisHolder().revThis();

                                                                       

function two(xs) {
  const w = xs[0];
  const x = xs[0];
  const v = x.v;
  const l = x.l;
  const o = x.o;
  w.v = text("new");
  w.l = [text("new")];
  w.o = { q: text("new") };
  churn();
  console.log("two", v, l.join(), o.q);
}

two([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, twoId: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, twoId: 1 },
]);

                                                                           

function names(h) {
  const ys = h.xs;
  const w = ys[0];
  const v = h.xs[0].v;
  const l = h.xs[0].l;
  const o = h.xs[0].o;
  w.v = text("new");
  w.l = [text("new")];
  w.o = { q: text("new") };
  churn();
  console.log("names", v, l.join(), o.q);
}

names({
  xs: [
    { v: text("a"), l: [text("a")], o: { q: text("a") }, namesId: 1 },
    { v: text("b"), l: [text("b")], o: { q: text("b") }, namesId: 1 },
  ],
});

                                                                             

function names2(h) {
  const ys = h.xs;
  const w = h.xs[0];
  const v = ys[0].v;
  const l = ys[0].l;
  const o = ys[0].o;
  w.v = text("new");
  w.l = [text("new")];
  w.o = { q: text("new") };
  churn();
  console.log("names2", v, l.join(), o.q);
}

names2({
  xs: [
    { v: text("a"), l: [text("a")], o: { q: text("a") }, names2Id: 1 },
    { v: text("b"), l: [text("b")], o: { q: text("b") }, names2Id: 1 },
  ],
});

                                                                             

class MethodHolder {
  t = { v: text("a"), l: [text("a")], o: { q: text("a") }, methodId: 1 };
  set() {
    const t = this.t;
    t.v = text("new");
    t.l = [text("new")];
    t.o = { q: text("new") };
  }
  method() {
    const v = this.t.v;
    const l = this.t.l;
    const o = this.t.o;
    this.set();
    churn();
    console.log("method", v, l.join(), o.q);
  }
}

new MethodHolder().method();

                                                                     

function ifBlock(xs) {
  const w = xs[0];
  if (c(true)) {
    const v = xs[0].v;
    const l = xs[0].l;
    const o = xs[0].o;
    w.v = text("new");
    w.l = [text("new")];
    w.o = { q: text("new") };
    churn();
    console.log("ifBlock", v, l.join(), o.q);
  }
}

ifBlock([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, ifId: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, ifId: 1 },
]);

                                                                       

function tryBlock(xs) {
  const w = xs[0];
  try {
    const v = xs[0].v;
    const l = xs[0].l;
    const o = xs[0].o;
    w.v = text("new");
    w.l = [text("new")];
    w.o = { q: text("new") };
    churn();
    console.log("tryBlock", v, l.join(), o.q);
  } finally {
    churn();
  }
}

tryBlock([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, tryId: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, tryId: 1 },
]);

                                                                     

function sw(xs) {
  const w = xs[0];
  switch (xs.length) {
    case 2: {
      const v = xs[0].v;
      const l = xs[0].l;
      const o = xs[0].o;
      w.v = text("new");
      w.l = [text("new")];
      w.o = { q: text("new") };
      churn();
      console.log("sw", v, l.join(), o.q);
    }
  }
}

sw([
  { v: text("a"), l: [text("a")], o: { q: text("a") }, swId: 1 },
  { v: text("b"), l: [text("b")], o: { q: text("b") }, swId: 1 },
]);

                                                                         

function arr2(xs) {
  const r = xs[0];
  const v = xs[0][0].v;
  const l = xs[0][0].l;
  const o = xs[0][0].o;
  r[0].v = text("new");
  r[0].l = [text("new")];
  r[0].o = { q: text("new") };
  churn();
  console.log("arr2", v, l.join(), o.q);
}

arr2([
  [
    { v: text("a"), l: [text("a")], o: { q: text("a") }, arr2Id: 1 },
    { v: text("b"), l: [text("b")], o: { q: text("b") }, arr2Id: 1 },
  ],
]);
