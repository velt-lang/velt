// `await` of an optional `Promise<unknown>` or `Promise<any>`: the result is an `unknown`, which holds
// `undefined` or `null` where there is no promise (#5484).
async function main() {
  const a = { st: 'k', p: Promise.resolve('v') };
  const r = a;
  console.log(r.st, await r.p);
  const e = {};
  console.log(await e.p, await e.q, await e?.p);
  const opt = (b) => b ? Promise.resolve(3) : undefined;
  const nul = (b) => b ? Promise.resolve(null) : null;
  console.log(await opt(true), await opt(false), await nul(true), await nul(false), (await nul(false)) === null, (await opt(false)) === undefined);
  const mixed = (k) => k === 0 ? undefined : k === 1 ? Promise.resolve() : Promise.resolve('m');
  console.log(await mixed(0), await mixed(1), await mixed(2));
  const either = (k) => k ? Promise.resolve([k]) : 'plain';
  console.log(await either(0), await either(2));
  async function adopt(b) { return opt(b); }
  console.log(await adopt(true), await adopt(false));
  const m = new Map ([['a', Promise.resolve(1)]]);
  console.log(await m.get('a'), await m.get('b'));
  const bad = () => Promise.reject(new Error('no'));
  try { await bad(); } catch (x) { console.log((x).message); }
}
main();
