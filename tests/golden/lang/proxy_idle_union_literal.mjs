// A member of a union of object types told apart by a literal, in a program with a `Proxy` that
// is never made: `{ kind: "some" }` is not taken for the `{ kind: "none" }` before it(#5909).

function orElse(o , other) {
  return o.kind === "some" ? o.value : other;
}
function which(o) {
  switch(o.n) {
    case 0:
      return "zero";
    case 1:
      return `one ${o.v}`;
    case 2:
      return `two ${o.v} ${o.w}`;
  }
}

function wrap(t) {
  return new Proxy(t , {});
}
class C {
  n = 1;
}
if(performance.now() < 0) {
  wrap(new C());
}

console.log(orElse({ kind: "some", value: 2.5 }, 0.5), orElse({ kind: "none" }, 0.5));
console.log(orElse({ kind: "some", value: "x" }, "?"), orElse({ kind: "none" }, "?"));
console.log(which({ n: 0 }), which({ n: 1, v: "a" }), which({ n: 2, v: 3, w: true }));
