// Node twin of sleep_zero_clamp.velt: `sleep(ms)` as a promise of `setTimeout(r, ms)`.
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const order = [];
const one = sleep(1).then(() => {
  order.push("one");
});
const zero = sleep(0).then(() => {
  order.push("zero");
});
await Promise.all([one, zero]);
console.log(order.join(", "));

const minus = sleep(-5).then(() => {
  order.push("minus");
});
const one2 = sleep(1).then(() => {
  order.push("one again");
});
await Promise.all([minus, one2]);
console.log(order.join(", "));

const t0 = performance.now();
await sleep(0);
console.log(performance.now() - t0 >= 1);
