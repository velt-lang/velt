// One object under two members of a union (#5379), through proxies, interface conversions, fields,
// generic code, nested arrays, `any` and set operations.

class Animal {
  name;
  constructor(name) {
    this.name = name;
  }
}

class Dog extends Animal {
  call() {
    return this.name;
  }
  shout() {
    return this.name + "!";
  }
}

class Puppy extends Dog {}

const p = new Puppy("p");
const loud = p;
const pet = loud;
const xs = [pet, loud, p];
console.log(
  "adapt",
  xs[0] === xs[1],
  xs[1] === xs[2],
  xs[0] === xs[2],
  new Set(xs).size,
  xs.indexOf(p),
  xs.lastIndexOf(pet),
);
const prox = new Proxy(new Animal("px"), {});
const ps = [prox, p];
console.log("proxy", ps.indexOf(prox), ps[0] === prox, ps[0] === ps[1]);
const pd = new Proxy(p, {});
const pa = pd;
const pp = [pd, pa];
console.log("proxy2", pp[0] === pp[1], pp.indexOf(p), new Set(pp).size, pp.includes(pd));
const pi = pd;
const pq = [pd, pi];
console.log("proxy3", pq[0] === pq[1], new Set(pq).size);
const m = new Map ();
for (const [i, x] of [p, new Dog("q"), new Animal("r")].entries()) {
  m.set(x, "v" + i);
}
console.log("map", m.get(p), m.get(p), m.size, m.has(new Animal("r")));
const rec = { k: p };
const v = p;
console.log("field", rec.k === v, rec.o === v, rec.k !== v, v === rec.k);

function find (ys, y) {
  for (let i = 0; i < ys.length; i++) {
    if (ys[i] === y) {
      return i;
    }
  }
  return -1;
}

console.log(
  "generic",
  find ([new Dog("z"), p ], p),
  find ([undefined, p ], p),
);
const nested = [[p ]];
console.log("nested", nested[0].includes(p), nested.flat().indexOf(p));

function sw(w, c) {
  switch (w) {
    case c:
      return "p";
    default:
      return "no";
  }
}

console.log(sw(p, p), sw(p, p), sw(p, new Dog("p")));
const un = p;
const uu = [p, p ];
console.log("unknown", uu[0] === uu[1], un === uu[1]);
const st = new Set ([p]);
const st2 = new Set ([p ]);
console.log("setops", st.isSubsetOf(st2), st.union(st2).size, st.intersection(st2).size);
