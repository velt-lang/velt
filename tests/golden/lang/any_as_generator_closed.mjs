// A generator held as `any` and read through a cast to a generator type: a loop left early, a
// destructuring and `return()` close it at once, though the `any` still holds it; a cast that is only
// dropped leaves it as it is, for the next one to go on (#5864).
// Node twin: any_as_generator_closed.mjs.
// check: no leaks
function* gen(at, fail) {
  try {
    yield 1;
    if (fail) {
      throw new Error("x");
    }
    yield 2;
    yield 3;
  } finally {
    console.log(at, "closed");
  }
}

function leave() {
  const held = gen("break", false);
  for (const v of held) {
    console.log(v);
    break;
  }
  console.log("after break", held.next().done);
}

leave();

function early(held) {
  for (const v of held) {
    if (v === 2) {
      return v;
    }
  }
  return 0;
}

const returned = gen("return", false);
console.log(early(returned));
console.log("after return");

const called = gen("call", false);
const typed = called;
console.log(typed.next().value);
console.log(typed.return().done);
console.log("after call", typed.next().done, called.next().done);

const taken = gen("take", false);
const [first] = taken;
console.log(first, "after take");

function step(held) {
  console.log((held).next().value);
}

const shared = gen("shared", false);
step(shared);
step(shared);
console.log("shared goes on");
for (const v of shared) {
  console.log(v);
}

const failing = gen("throw", true);
try {
  for (const v of failing) {
    console.log(v);
  }
} catch (e) {
  console.log("caught", (e).message);
}

                                        
const boxed = { items: gen("box", false) };
for (const v of (boxed).items) {
  console.log(v);
  break;
}
console.log("after box", boxed.items.next().done);

const unread = gen("unread", false);
(unread).return();
console.log("after unread", unread.next().done);

const dropped = gen("dropped", false);

function make(held) {
  const typed = held;
  return typeof typed === "object" ? 1 : 0;
}

console.log(make(dropped));
for (const v of dropped) console.log(v);

// Its cleanup runs once, before what comes after the loop.
function* outer(held) {
  try {
    for (const v of held) {
      yield v * 10;
    }
  } finally {
    console.log("outer closed");
  }
}

const nested = gen("nested", false);
for (const v of outer(nested)) {
  console.log(v);
  break;
}
console.log("after nested", nested.next().done);
