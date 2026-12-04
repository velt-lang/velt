// The Node twin of tests/golden/std/catch_trial_std_load_message.velt; its .out is what Node 22 prints.
const px = new Proxy({ a: 1 }, {
  set(t, k, v) {
    throw new TypeError("trap " + String(k));
  },
});
const fz = [1];
Object.freeze(fz);
let acc = 0;
async function g() {
  try { fz.push(2); } catch (e) { console.log("caught", (e).message); }
}
g().then(() => console.log("done", fz.length));
