// The Node twin of tests/golden/std/catch_trial_std_load_element.velt; its .out is what Node 22 prints.
const px = new Proxy({ a: 1 }, {
  set(t, k, v) {
    throw new TypeError("trap " + String(k));
  },
});
const fz = [1];
Object.freeze(fz);
let acc = 0;
async function g() {
  try { fz[0] = 3; } catch (e) { return "frozen " + fz[0]; }
  return "written " + fz[0];
}
g().then((v) => console.log("r", v));
