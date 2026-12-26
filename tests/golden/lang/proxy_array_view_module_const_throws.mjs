// A module's constant is a view of a proxy, and nothing else in the program is made an array of an
// `any`: what the proxy's trap throws in a function that reads the constant reaches the `catch` of
// its caller, also through a generic function (#7066).
let boom = false;
const source = new Proxy([1.5, 2], {
  get(o, k) {
    if (boom && k !== "length") {
      throw new RangeError("trap");
    }
    return o[k];
  },
});
const xs = source;

function first(a) {
  return a[0];
}

function direct() {
  return xs[1];
}

function generic() {
  return first(xs);
}

console.log(direct(), generic());
boom = true;
for (const f of [direct, generic]) {
  try {
    console.log(f());
  } catch (e) {
    console.log(e.message);
  }
}
