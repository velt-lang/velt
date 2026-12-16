// A union of function types written alike (`(() => void) | (() => void)`): each written function
// type has an error-set variable of its own, so the two would be two members until the sets are
// solved. They are one member, whose set has the errors of both, so a function given for it is
// that member and calls through it throw as in JavaScript (#5041).

// An array of them, one function that throws: the call that throws is caught.
const h = [() => {}, () => { throw new Error("x"); }];
for (const f of h) {
  try {
    f();
    console.log("ran");
  } catch (e) {
    console.log("caught", e.message);
  }
}

// One value, and both functions throwing (the sets come out the same).
const one = () => { throw new Error("one"); };
try {
  one();
} catch (e) {
  console.log("caught", e.message);
}
const both = [
  () => { throw new Error("a"); },
  () => { throw new Error("b"); },
];
for (const f of both) {
  try {
    f();
  } catch (e) {
    console.log("caught", e.message);
  }
}

// With a member that is not a function between them.
const xs = ["s", () => { throw new Error("mixed"); }, () => { console.log("ran mixed"); }];
for (const x of xs) {
  if (typeof x === "string") {
    console.log("string", x);
    continue;
  }
  try {
    x();
  } catch (e) {
    console.log("caught", e.message);
  }
}

// A result type written so, given by a conditional, and one with parameters and `| null`.
function pick(c) {
  return c ? () => 1 : () => { throw new Error("no"); };
}
for (const c of [true, false]) {
  try {
    console.log(pick(c)());
  } catch (e) {
    console.log("caught", e.message);
  }
}
const g = (x) => {
  if (x > 1) {
    throw new Error("big");
  }
  return x;
};
for (const n of [1, 2]) {
  try {
    console.log(g ? g(n) : -1);
  } catch (e) {
    console.log("caught", e.message);
  }
}
