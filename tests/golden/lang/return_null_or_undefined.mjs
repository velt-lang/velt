// `return null`, `return undefined` and `return;` in one function without a written result keep
// apart what they give, also beside an `unknown`. Its Node twin is the `.mjs`.
function u() {
  return 1;
}

function f(k) {
  if (k === 0) {
    return null;
  }
  if (k === 1) {
    return undefined;
  }
  if (k === 3) {
    return;
  }
  return "a";
}

function g(k) {
  if (k === 0) {
    return null;
  }
  if (k === 1) {
    return undefined;
  }
  if (k === 3) {
    return;
  }
  return u();
}

const a = async (k) => {
  if (k === 0) {
    return null;
  }
  if (k === 1) {
    return undefined;
  }
  return u();
};
console.log(f(0), f(1), f(2), f(3));
console.log(g(0), g(1), g(2), g(3));

async function main() {
  console.log(await a(0), await a(1), await a(2));
}

main();
