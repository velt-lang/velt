class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function holdOne(q) { try { return await q; } catch (e) { return 0; } }
async function oneFail() { throw new Boom("first"); }
async function rejects() { await Promise.resolve(0); console.log("throwing"); throw new Boom("late"); }
async function claimLate(q) { await sleep(50); try { await q; } catch (e) { console.log("late claim took it"); } }
async function main() {
  const one = await (holdOne(oneFail()));
  await sleep(1);
  const hs = [];
  for (let i = 0; i < 20; i++) { hs.push(holdOne(Promise.resolve(i))); }
  for (const h of hs) { await h; }
  void (claimLate(rejects()));
  await sleep(200);
  console.log("after", one);
}
await main();
