// Node twin of tests/golden/lang/any_generator_destructure_order.velt.
function* inner() {
  try {
    console.log("inner yield 1");
    yield 1;
    console.log("inner yield 2");
    yield 2;
    console.log("inner yield 3");
    yield 3;
  } finally {
    console.log("inner closed");
  }
}

function* outer() {
  try {
    console.log("outer yield inner");
    yield inner();
    console.log("outer yield 10");
    yield 10;
    console.log("outer yield 20");
    yield 20;
  } finally {
    console.log("outer closed");
  }
}

function* gaps() {
  try {
    console.log("yield undefined");
    yield undefined;
    console.log("yield 2");
    yield 2;
    console.log("yield 3");
    yield 3;
  } finally {
    console.log("closed");
  }
}

function* records() {
  try {
    console.log("yield record");
    yield { k: "key", n: 4 };
    console.log("yield 5");
    yield 5;
  } finally {
    console.log("records closed");
  }
}

function* holder() {
  try {
    console.log("holder yield gaps");
    yield gaps();
    console.log("holder yield 1");
    yield 1;
  } finally {
    console.log("holder closed");
  }
}

function boom() {
  console.log("default runs");
  throw new Error("bad default");
}

function fill() {
  console.log("default fills");
  return 9;
}

class Box {
  v = 0;
  set x(v) {
    console.log("set x", v);
    this.v = v;
  }
  get x() {
    return this.v;
  }
}

// A pattern in a generator's body: closed the same way.
function* relay(h) {
  const [a, b] = h;
  console.log("relay", a, b);
  yield 1;
}

function main() {
  const h = outer();
  const [[a, b], c] = h;
  console.log("result", a, b, c);

  const p = outer();
  const [[x], , z] = p;
  console.log("holes", x, z);

  const g = gaps();
  try {
    const [d = boom(), e] = g;
    console.log("not reached", d, e);
  } catch (err) {
    console.log("caught", err instanceof Error, err.message);
  }

  const f = gaps();
  const [u = fill(), w] = f;
  console.log("filled", u, w);

  const box = new Box();
  let y = 0;
  const s = gaps();
  [box.x, y] = s;
  console.log("assigned", box.x, y);

  let q = 0;
  let r = 0;
  const t = gaps();
  [q = fill(), r] = t;
  console.log("assigned", q, r);

  const o = records();
  const [{ k, n }, m] = o;
  console.log("record", k, n, m);

  // A nested default that throws: the inner generator is closed, then the outer one.
  const nested = holder();
  try {
    const [[i1 = boom(), i2], i3] = nested;
    console.log("not reached", i1, i2, i3);
  } catch (err) {
    console.log("caught", err.message);
  }

  for (const v of relay(gaps())) {
    console.log("relayed", v);
  }

  // An array is still read by index.
  const arr = [1, [2, 3]];
  const [one, [two, three], four = fill()] = arr;
  console.log("array", one, two, three, four);
}

main();
