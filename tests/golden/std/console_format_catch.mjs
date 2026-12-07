// The Node twin of tests/golden/std/console_format_catch.velt: `console.log` with a format
// string known only when the program runs, in the `catch` of a frozen array's write.
function writes(xs, tag) {
  try {
    xs[0] = 7;
  } catch (e) {
    console.log(tag, "caught", e.message);
  }
  try {
    xs.push(1);
  } catch (e) {
    console.log(tag, "push", e.name);
  }
  const line = tag + " %s!";
  try {
    xs.unshift(2);
  } catch (e) {
    console.log(line, e.message);
  }
  try {
    xs[0] = 8;
  } catch (e) {
    console.log(line, e.name, 1, true);
  }
  console.log(tag, xs.length, xs[0]);
}

const open = [5];
const frozen = [5];
if (Math.random() < 2) {
  Object.freeze(frozen);
}
writes(open, "open");
writes(frozen, "frozen");
