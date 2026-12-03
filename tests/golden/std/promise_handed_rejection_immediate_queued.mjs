class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function rejectsSoon() { await Promise.resolve(0); console.log("throwing"); throw new Boom("held"); }
async function holder(q) { await sleep(50); }
async function main() {
  setImmediate(async () => { console.log("immediate"); });
  const h = (holder(rejectsSoon()));
  await sleep(5);
  console.log("after");
  await h;
}
await main();
