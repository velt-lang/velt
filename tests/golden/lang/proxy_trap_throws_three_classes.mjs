// A proxy trap's error in a function that throws three classes of error (#5493) reaches the
// `catch`: what one trap throws is itself a union (`RangeError`, and the `TypeError` of an answer
// of `false`), a part of the function's.
class Rec {
  a = 1;
  b = 2;
  c = 3;
}

const r = new Proxy(new Rec(), {
  get(t, k, q) {
    if (k === "a") {
      throw new TypeError("A");
    }
    return Reflect.get(t, k, q);
  },
  set(t, k, v, q) {
    if (k === "b") {
      throw new RangeError("B");
    }
    return Reflect.set(t, k, v, q);
  },
  has(t, k) {
    if (k === "c") {
      throw new SyntaxError("C");
    }
    return Reflect.has(t, k);
  },
});

function three(x, i) {
  if (i === 0) {
    return "" + x.a;
  }
  if (i === 1) {
    x.b = 5;
    return "s";
  }
  if (i === 2) {
    x.c = 6;
    return "c" + x.c;
  }
  throw new Error("D");
}

function four(x, i) {
  if (i === 4) {
    return "" + ("c" in x);
  }
  if (i === 5) {
    throw new URIError("E");
  }
  return three(x, i);
}

function inner(x, i) {
  try {
    if (i === 6) {
      throw new EvalError("F");
    }
    if (i === 1) {
      x.b = 5;
    }
    return four(x, i);
  } catch (e) {
    return "inner " + (e).name + " " + (e).message;
  }
}

for (const i of [0, 1, 2, 3, 4, 5]) {
  for (const f of [three, four, inner]) {
    try {
      console.log(i, f(r, i));
    } catch (e) {
      console.log(i, (e).name, (e).message, e instanceof RangeError);
    }
  }
}
console.log(inner(r, 6));
