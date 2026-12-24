// check: no leaks
// Closing a generator that passes on another one's values (`yield* held`) closes that one there,
// though others still hold it: a loop left early, a destructuring, `return()`, through generators
// in between, called directly or by themselves. One that is only dropped leaves it as it is: it
// goes on where it was (#5938).
function* inner(n) {
  try {
    yield 1;
    yield 2;
    yield 3;
  } finally {
    console.log("closed", n);
  }
}

                                                         

function* walk(t) {
  if (t === null) {
    return;
  }
  if (t.held !== null) {
    yield* t.held;
  }
  yield* walk(t.l);
}

const tree = { l: { l: null, held: inner("deep") }, held: null };
for (const v of walk(tree)) {
  console.log(v);
  break;
}
console.log("end 1");

function* walk2(t) {
  if (t === null) {
    return;
  }
  if (t.held !== null) {
    yield* t.held;
  }
  for (const v of walk2(t.l)) {
    yield v;
  }
}

const tree2 = { l: { l: null, held: inner("deep2") }, held: null };
for (const v of walk2(tree2)) {
  console.log(v);
  break;
}
console.log("end 2");
const h3 = inner("h3");

function* o3() {
  for (const v of m3()) {
    yield v * 10;
  }
}

function* m3() {
  yield* h3;
}

for (const v of o3()) {
  console.log(v);
  break;
}
console.log("end 3");
const h4 = inner("h4");

function* o4() {
  yield* h4;
}

try {
  for (const v of o4()) {
    console.log(v);
    throw new Error("x");
  }
} catch (e) {
  console.log((e).message);
}
console.log("end 4");
const h5 = inner("h5");

function* o5() {
  yield* h5;
}

outer: for (let i = 0; i < 2; i++) {
  for (const v of o5()) {
    console.log(i, v);
    continue outer;
  }
}
console.log("end 5");
const h6 = inner("h6");

function* o6() {
  yield* h6;
  yield 9;
}

console.log([...o6()], h6.next().done);
const h7 = inner("h7");

class C {
  *[Symbol.iterator]() {
    yield* h7;
  }
}

for (const v of new C()) {
  console.log(v);
  break;
}
console.log("end 7");
const h8 = inner("h8");

function* o8() {
  yield* h8;
}

{
  for (let i = 0; i < 2; i++) {
    const g = o8();
    console.log(g.next().value);
  }
}
console.log(h8.next().value);
console.log(h8.next().done);
const h9 = inner("h9");

function* o9() {
  try {
    yield* h9;
  } finally {
    console.log("o9");
  }
}

const g9 = o9();
console.log(g9.next().value);
g9.return();
console.log("end 9");
const ha = inner("ha");

function* oa() {
  yield* ha;
}

const ga = oa();
ga.return();
console.log(ha.next().value);
ha.return();
const hb = inner("hb");

function* ob() {
  yield* hb;
}

const [b1, b2] = ob();
console.log(b1, b2, "end b");
const hc = inner("hc");

function pick() {
  return hc;
}

function* oc() {
  yield* pick();
}

for (const v of oc()) {
  console.log(v);
  break;
}
console.log("end c");

function find(it) {
  for (const v of it) {
    return v;
  }
  return 0;
}

const hd = inner("hd");

function* od() {
  yield* hd;
}

console.log(find(od()), "end d");

function* throwing(n) {
  if (n < 0) {
    throw new RangeError("neg");
  }
  yield n;
}

// As one of a wider error type.
const wide = inner("wide");

function choose(b) {
  return b ? wide : throwing(1);
}

for (const v of choose(true)) {
  console.log(v);
  break;
}
console.log("end wide");
const kept = inner("kept");

function chooseKept() {
  return throwing(1).next().done ? throwing(1) : kept;
}

{
  const g = chooseKept();
  console.log(g.next().value);
}
console.log(kept.next().value);
kept.return();
