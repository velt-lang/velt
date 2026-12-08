// The Node twin of tests/golden/std/catch_trial_std_load.velt; its .out is what Node 22 prints.
const px = new Proxy({ a: 1 }, {
  set(t, k, v) {
    throw new TypeError("trap " + String(k));
  },
});
const fz = [1];
Object.freeze(fz);
let acc = 0;
async function g(n) {
  let k = 0;
  try { acc = 5; fz.push(2); }
  catch (e) { k = 47; }
  return k + n;
}
g(0).then((v) => console.log("r", v, acc)).catch((e) => console.log("u", (e).message, acc));
