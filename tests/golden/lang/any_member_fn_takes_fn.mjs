
const held = {
  start: (work) => {
    work();
    return 1;
  },
  twice: (work) => work() + work(),
};
const typed = held;
console.log(typed.start(() => console.log("in")));
let n = 1;
console.log(typed.twice(() => n++));
try {
  typed.start(() => {
    throw new RangeError("no");
  });
} catch (e) {
  console.log("caught", String(e));
}
