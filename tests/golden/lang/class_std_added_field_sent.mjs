const spawn = (f) => f();
// A field that the program added to an object of a class of std's is there in a task the object is sent to, and
// comes back with it: to the program it is one object.

const get = (v) => (v).label ?? "none";
function made(label) {
  const m = new Map([["k", 1]]);
  (m).label = label;
  return m;
}
async function main() {
  const m = made("here");
  console.log(await spawn(async () => `${m.size} ${get(m)}`), get(m));
  const back = await spawn(async () => made("in the task"));
  console.log(back.size, get(back));
  const e = new Error("x");
  (e).label = "error";
  console.log(await spawn(async () => get(e)));
  const again = async () => get(m);
  console.log(await again(), await again(), get(m));
}
await main();
