// check: no leaks
// Generic functions that call each other at a growing type argument behind a primitive type
// predicate, and throw an error class of that argument there: error inference finishes, as it
// does for one function that calls itself (#5844).
                                                                                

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

function inner (t, depth) {
  if (isPrimitive(t)) {
    if (depth > 9) throw new Fail(t);
    return outer({ i: t }, depth + 1);
  }
  return JSON.stringify(t);
}

// No test of its own: what `inner` throws under its test passes through here.
function outer (t, depth) {
  return inner(t, depth);
}

// Three functions, growing through an array and an object.
function first (t, depth) {
  return second(t, depth) + "1";
}
function second (t, depth) {
  return third([t], t, depth) + "2";
}
function third (ts, t, depth) {
  if (isPrimitive(t)) {
    if (depth > 9) throw new Fail(t);
    return first({ o: t }, depth + 1) + "3";
  }
  return JSON.stringify(ts);
}

// A method of a generic class in the cycle.
class Walker {
  seen = [];
  walk (state, t, depth) {
    this.seen.push(state);
    return step(this, state, t, depth);
  }
}
function step (w, state, t, depth) {
  if (isPrimitive(t)) {
    if (depth > 9) throw new Fail(t);
    return w.walk(state, [t], depth + 1);
  }
  return `${w.seen.length} ${JSON.stringify(t)}`;
}

function outerNumber(depth) {
  try {
    return outer(5, depth);
  } catch (e) {
    return e instanceof Fail ? `Fail ${e.v}` : "other";
  }
}
function innerText(depth) {
  try {
    return inner("s", depth);
  } catch (e) {
    return e instanceof Fail ? `Fail ${e.v}` : "other";
  }
}
function firstFlag(depth) {
  try {
    return first(true, depth);
  } catch (e) {
    return e instanceof Fail ? `Fail ${e.v}` : "other";
  }
}
function walked(depth) {
  try {
    return new Walker ().walk("st", 7, depth);
  } catch (e) {
    return e instanceof Fail ? `Fail ${e.v}` : "other";
  }
}

for (const depth of [0, 12]) {
  console.log(outerNumber(depth), innerText(depth), firstFlag(depth), walked(depth));
}
console.log(outer({ a: 1 }, 12), first([1], 12));
