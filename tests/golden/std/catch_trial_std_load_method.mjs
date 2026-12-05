// The Node twin of tests/golden/std/catch_trial_std_load_method.velt; its .out is what Node 22 prints.
const px = new Proxy({ a: 1 }, {
  set(t, k, v) {
    throw new TypeError("trap " + String(k));
  },
});
const fz = [1];
Object.freeze(fz);
let acc = 0;
class Runner {
  async run() {
    try { fz.push(2); } catch (e) { return 9; }
    return 0;
  }
}
new Runner().run().then((v) => console.log("r", v));
