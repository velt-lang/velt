// A write into a frozen array through a view of another type is refused with an error that the `catch`
// around the call takes, as in Node: what is done with a view of an array may throw, whether or not a
// proxy is behind it (velt_vir lower/can_throw/array_views.rs `view_errors`).
const held = Object.freeze([1, 2]);
const seen = held;

function set(xs) {
  xs[0] = 5;
}

try {
  console.log(seen.length);
  set(seen);
  console.log("went on");
} catch (e) {
  console.log("caught", String(e));
}
