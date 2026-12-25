// check: no leaks
// A generic function that calls itself with a growing type argument behind a primitive type
// predicate, and throws an error class of that argument besides another error: no instance past
// the predicate throws it, and the union of the first ones takes both (#5841).
                                                                                

function isPrimitive(value) {
  return value === null || (typeof value !== "object" && typeof value !== "function");
}

class Fail extends Error {
  v;
  constructor(v) {
    super("fail");
    this.v = v;
  }
}

class Deep extends Error {
  depth;
  constructor(depth) {
    super("deep");
    this.depth = depth;
  }
}

function wrap (target, depth) {
  if (depth < 0) throw new Deep(depth);
  if (isPrimitive(target)) {
    if (depth > 9) throw new Fail(target);
    return wrap({ value: target }, depth + 1);
  }
  if (depth > 5) throw new RangeError("range " + depth);
  return JSON.stringify(target);
}

function listed (item, depth) {
  if (isPrimitive(item)) {
    if (depth === 3) throw new Fail(item);
    return listed([item], depth + 1);
  }
  if (depth > 7) throw new Deep(depth);
  return JSON.stringify(item);
}

function text(f) {
  try {
    return f();
  } catch (e) {
    return (e).name + " " + (e).message;
  }
}

function objects(depth) {
  try {
    return wrap({ a: 1 }, depth);
  } catch (e) {
    return (e).message;
  }
}

function typed(x, depth) {
  try {
    return wrap(x, depth);
  } catch (e) {
    if (e instanceof Fail) return `Fail ${e.v}`;
    return e instanceof Deep ? `Deep ${e.depth}` : (e).message;
  }
}

console.log(typed(true, 0), typed(false, 10), typed(true, -1), typed(true, 6));
console.log(text(() => wrap("s", 1)), text(() => wrap(2, 12)), objects(8), objects(1));
console.log(text(() => listed(1, 0)), text(() => listed("x", 3)), text(() => listed("x", 8)));
