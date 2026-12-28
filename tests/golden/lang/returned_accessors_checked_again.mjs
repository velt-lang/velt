// Node twin of returned_accessors_checked_again.velt: prints its .out.

const IDLE = Object.freeze({
  state: "idle",
  value: null,
  match: (arms) => arms.idle?.(),
  refresh: () => Promise.resolve(),
});

function plainFirst(depth) {
  if (depth === 0) {
    return IDLE;
  }
  const inner = { st: "ready", data: null };
  inner.st += [depth - 1].map((d) => told(d)).join("");
  return {
    get state() {
      return inner.st;
    },
    get value() {
      return inner.data;
    },
    match(arms) {
      return inner.st === "idle" ? arms.idle?.() : arms.ready?.();
    },
    refresh: () => Promise.resolve(),
  };
}

function told(depth) {
  const v = plainFirst(depth);
  return " after " + String(v.state);
}

for (const depth of [0, 1, 2]) {
  const v = plainFirst(depth);
  console.log(v.state, v.value, v.match({ idle: () => "i", ready: () => "r" }));
}

// The literal first, and of other types.
function getterFirst(depth) {
  let reads = 0;
  if (depth > 0) {
    const below = [depth - 1].map((d) => size(d));
    return {
      get n() {
        reads++;
        return below[0] + 1;
      },
      get seen() {
        return reads;
      },
    };
  }
  return { n: "none", seen: false };
}

function size(depth) {
  const v = getterFirst(depth);
  return typeof v.n === "number" ? v.n : 10;
}

for (const depth of [0, 1, 2]) {
  const v = getterFirst(depth);
  console.log(v.n, v.n, v.seen);
}

// Three members, two of them literals with accessors of the same names, one with a setter.
function counter(kind) {
  if (kind === 0) {
    return { count: 0, step: 1 };
  }
  let count = [kind - 1].map((k) => start(k))[0];
  if (kind === 1) {
    return {
      get count() {
        return count;
      },
      step: 1,
    };
  }
  return {
    get count() {
      return count;
    },
    set count(v) {
      count = v * 2;
    },
    step: 2,
  };
}

function start(kind) {
  const c = counter(kind);
  return c.count + c.step;
}

// A caller hands it on, reads it and writes it: one object.
function handed(kind) {
  const c = counter(kind);
  return c;
}

function bump(c) {
  c.count += c.step;
}

const own = handed(0);
const same = own;
bump(own);
console.log(own.count, same.count, own === same);
const read = handed(1);
console.log(read.count, read.step);
const set = handed(2);
const alias = set;
bump(set);
console.log(set.count, alias.count);
alias.count = 5;
console.log(set.count, set === alias, Object.keys(set).join());
