class Boom extends Error {}
async function rejectsSoon(tag) { await Promise.resolve(0); throw new Boom(tag); }
async function hops() { await Promise.resolve(0); await Promise.resolve(0); await Promise.resolve(0); }
async function main() {
  { const p = rejectsSoon("copy"); const q = p; await hops(); try { await q; } catch (e) { console.log("awaited copy", e.message); } }
  { const p = rejectsSoon("original"); const q = p; await hops(); try { await p; } catch (e) { console.log("awaited original", e.message); } }
  { const p = rejectsSoon("catch"); const q = p; await hops(); await q.catch((e) => { console.log("catch", e.message); return 0; }); }
  { const p = rejectsSoon("then"); const q = p; await hops(); await q.then((v) => v, (e) => { console.log("then", e.message); return 0; }); }
  { const p = rejectsSoon("all"); const q = p; await hops(); try { await Promise.all([q]); } catch (e) { console.log("all", e.message); } }
  { const p = rejectsSoon("race"); const q = p; await hops(); try { await Promise.race([q]); } catch (e) { console.log("race", e.message); } }
  { const p = rejectsSoon("finally"); const q = p; await hops(); try { await q.finally(() => { console.log("fin"); }); } catch (e) { console.log("finally", e.message); } }
  console.log("end");
}
await main();
