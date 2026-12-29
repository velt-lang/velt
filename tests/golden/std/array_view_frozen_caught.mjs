// What a view of an array refuses reaches the `catch` its function is called in: a write into a frozen
// original, by index and by std's own methods, and (Velt's own check) an element that isn't of the
// view's type. Each in a function of its own, in one of a generic type and in a callback, with no
// `Proxy` in the program (velt_vir lower/can_throw/array_views.rs `view_faults`).
const held = Object.freeze([1, 2]);
const seen = held;
const mixed = Object.freeze([1, "two", 3]);
const numbers = mixed;

function tell(name, run) {
  try {
    run();
    console.log(name, "went on");
  } catch (e) {
    console.log(name, e instanceof TypeError);
  }
}

function set(xs) {
  xs[0] = 5;
}

function put(xs, x) {
  xs[0] = x;
}

function both(xs) {
  try {
    set(xs);
  } finally {
    console.log("finally");
  }
  return "no error";
}

try {
  console.log(seen.length);
  set(seen);
  console.log("went on");
} catch (e) {
  console.log("caught", String(e));
}
tell("here", () => {
  seen[1] = 7;
});
tell("function", () => set(seen));
tell("generic", () => put(seen, 6));
tell("finally", () => {
  console.log(both(seen));
});
tell("push", () => {
  seen.push(3);
});
tell("pop", () => {
  seen.pop();
});
tell("sort", () => {
  seen.sort((a, b) => (a < b ? 1 : -1));
});
tell("fill", () => {
  seen.fill(0);
});
tell("reverse", () => {
  seen.reverse();
});
tell("splice", () => {
  seen.splice(0, 1);
});
tell("number", () => put(numbers, 4));
// An array of the same type that is no view goes on as before.
const own = [3, 1, 2];
tell("own", () => {
  set(own);
  put(own, 6);
  own.sort((a, b) => (a < b ? -1 : 1));
});
console.log(own.join(), JSON.stringify(held), JSON.stringify(mixed));
