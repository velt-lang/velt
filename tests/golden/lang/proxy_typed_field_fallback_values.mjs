// Node twin of tests/golden/lang/proxy_typed_field_fallback_values.velt.
class SigxError extends Error {}

let failing = "nope";

const state = new Proxy(
  { name: "m" },
  {
    get(t, k, r) {
      if (k === failing) {
        throw new SigxError("read " + String(k));
      }
      return Reflect.get(t, k, r);
    },
  },
);


const byArrow = (a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0);

const byExpr = function (a, b) {
  return a.name < b.name ? 1 : a.name > b.name ? -1 : 0;
};

function byDecl(a, b) {
  return a.name.length - b.name.length;
}

const byAlias = byDecl;

const byModule = (a, b) => (a.name > b.name ? -1 : a.name < b.name ? 1 : 0);

const xs = [state, { name: "b" }, { name: "zz" }];

function sortLocal() {
  const byLocal = (a, b) => (a.name < b.name ? -1 : 1);
  const again = byLocal;
  xs.sort(again);
}

function sortModule() {
  xs.sort(byModule);
}

function names() {
  return xs.map((p) => p.name).join(",");
}

xs.sort(byArrow);
console.log("arrow", names());
xs.sort(byExpr);
console.log("expression", names());
xs.sort(byAlias);
console.log("alias", names());
sortLocal();
console.log("local", names());
sortModule();
console.log("module", names());

function read() {
  return state.name;
}

failing = "name";
try {
  console.log(read());
} catch (e) {
  console.log("caught", e instanceof SigxError, (e).message);
}
xs.forEach((p) => {
  try {
    console.log(p.name);
  } catch (e) {
    console.log("callback caught", (e).message);
  }
});
