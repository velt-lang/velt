class Boom extends Error {}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function holdOne(q) { try { return await q; } catch (e) { return 0; } }
async function oneFail() { throw new Boom("x"); }
async function rejects() { await Promise.resolve(0); throw new Boom("late"); }
async function claimLate(q) { await sleep(30); try { await q; } catch (e) { console.log("late claim took it"); } }
async function laterLister() { await sleep(20); void claimLate(rejects()); await sleep(200); console.log("after"); }
async function main() { void laterLister(); const x = await holdOne(oneFail()); console.log("root done", x); }
await main();
