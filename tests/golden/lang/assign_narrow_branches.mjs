// The Node twin of tests/golden/lang/assign_narrow_branches.velt; its .out is what Node 22 prints.
// A variable assigned a conditional whose branches both give a value is not null after it, as in
// TypeScript, also where each branch converts on its own (`c = test ? m.d : m`) and the variable
// is captured from the enclosing function. A module variable assigned and then returned gives
// its value's type to the inferred result (#379).

function lazy (loader) {
  let component = null;
  let promise = null;
  function ensureLoad() {
    if (!promise) {
      promise = loader().then((mod) => {
        component = typeof mod === "object" && mod !== null && "default" in mod ? (mod).default : (mod);
        return component;
      });
    }
    return promise;
  }
  return ensureLoad;
}

function pickName(mod) {
  let name = null;
  return () => {
    name = typeof mod !== "string" ? mod.name : mod;
    return name;
  };
}

let last = null;
function remember(n) {
  last = n * 2;
  return last;
}
const kept = remember(21);
const viaArrow = (n) => {
  last = n > 0 ? n : -n;
  return last;
};
const fromArrow = viaArrow(-5);

const load = lazy(async () => ({ default: 7 }));
load().then((v) => console.log("lazy", v, load() === load()));
console.log(pickName({ name: "a" })(), pickName("b")());
console.log(kept, fromArrow, last);
