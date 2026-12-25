// A `push` of several items whose item takes the receiver out of its own outer array, however that
// array is named (#5506): the items go to the array read first.
class H {
  rows = [["r0"], ["r1"]];
}

const run = (name, f) => {
  const h = new H();
  const last = h.rows[1];
  f(h);
  console.log(name, last.join(), JSON.stringify(h.rows));
};
const maybe = (h) => (h.rows.length > 0 ? h : undefined);
run("chain", (h) => {
  const o = maybe(h);
  h.rows[1].push(String(o?.rows.pop()?.length), "x");
});
run("choice", (h) => {
  h.rows[1].push(String((h.rows.length > 5 ? [["z"]] : h.rows).pop() .length), "x");
});
run("or", (h) => {
  const o = h.rows;
  h.rows[1].push(String((o ?? [["z"]]).pop() .length), "x");
});
run("alias", (h) => {
  const o = h.rows;
  h.rows[1].push(String(o.pop() .length), "x");
});
run("cast", (h) => {
  h.rows[1].push(String((h.rows).pop() .length), "x");
});
run("shift", (h) => {
  h.rows[1].push(String(h.rows.shift() .length), "x");
});
run("splice", (h) => {
  h.rows[1].push(String(h.rows.splice(0, 2).length), "x");
});
run("spread", (h) => {
  h.rows[1].push(...h.rows.pop(), "x");
});
run("comma", (h) => {
  h.rows[1].push((h.rows.pop(), "c"), "x");
});
run("reverse", (h) => {
  h.rows[1].push(String(h.rows.reverse().length), "x");
});
