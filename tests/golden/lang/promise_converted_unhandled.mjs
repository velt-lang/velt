"use strict";
// A rejection nobody handles ends the program at the checkpoint after it, as in Node, also where the
// promise is kept beside ones that reject with another class and so is converted (#6682). Handled in
// time, by a combinator, a `catch` of its own or an `await`, it is quiet.
class Failed extends Error {
}
class Other extends Error {
}
async function a(fails) {
  if (fails) {
    throw new Failed("a");
  }
  return 1;
}
async function b(fails) {
  if (fails) {
    throw new Other("b");
  }
  return 2;
}
function turn() {
  return new Promise((r) => setTimeout(r, 1));
}
async function main() {
  const settled = await Promise.allSettled([a(true), b(true)]);
  console.log(settled.map((r) => r.status));
  const raced = [a(false), b(true)];
  console.log(await Promise.race(raced), await Promise.any(raced));
  const caught = [a(true), b(false)];
  console.log(await Promise.all(caught.map((p) => p.catch(() => 7))));
  await turn();
  console.log("quiet so far");
  const lost = [a(false), b(true)];
  await turn();
  console.log("not reached", lost.length);
}
main();
