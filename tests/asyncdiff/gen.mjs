// Generates strict TypeScript programs about promises and async code.
// usage: node gen.mjs <outdir> <firstSeed> <count>
import fs from "node:fs";
let S = 1;
const rnd = () => { S = (S + 0x6d2b79f5) | 0; let t = Math.imul(S ^ (S >>> 15), 1 | S); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const ri = (n) => Math.floor(rnd() * n);
const pick = (a) => a[ri(a.length)];
const chance = (p) => rnd() < p;
let uid = 0, budget = 0, G;
const name = (p) => p + uid++;

// ---- types
const num = { k: "num" }, str = { k: "str" }, bool = { k: "bool" }, rec = { k: "rec" }, shape = { k: "shape" }, big = { k: "big" };
const arr = (e) => ({ k: "arr", e }), opt = (e) => ({ k: "opt", e }), nul = (e) => ({ k: "nul", e }), tup = (es) => ({ k: "tup", es });
const box = (e) => ({ k: "box", e }), ns = { k: "ns" }, map = (e) => ({ k: "map", e });
const ty = (t) => {
  switch (t.k) {
    case "num": return "number"; case "str": return "string"; case "bool": return "boolean"; case "big": return "bigint";
    case "rec": return "Rec"; case "shape": return "Shape"; case "ns": return "number | string";
    case "arr": return ["opt", "nul", "ns"].includes(t.e.k) ? `(${ty(t.e)})[]` : ty(t.e) + "[]";
    case "opt": return ty(t.e) + " | undefined"; case "nul": return ty(t.e) + " | null";
    case "tup": return `[${t.es.map(ty).join(", ")}]`; case "box": return `Box<${ty(t.e)}>`; case "map": return `Map<string, ${ty(t.e)}>`;
  }
};
const same = (a, b) => ty(a) === ty(b);
const base = () => pick([num, num, str, str, bool, rec, shape, ns]);
const anyT = () => { const r = ri(12); return r < 7 ? base() : r === 7 ? arr(base()) : r === 8 ? opt(base()) : r === 9 ? nul(base()) : r === 10 ? tup([base(), base()]) : chance(0.7) ? box(base()) : map(base()); };

const words = ["a", "bc", "déjà", "", "long text that lives on the heap", "x1", "zero", "0"];
const strLit = () => JSON.stringify(pick(words));
const numLit = () => String(pick([0, 1, 2, 3, 7, 10, 0.5, 2.25, -1, 100, 1e9, 4294967296]));

// ---- context: {vars:[{n,t,m}], ps:[{n,t}], async, gen, loop, fin}
const sub = (c, o = {}) => ({ ...c, vars: [...c.vars], ps: [...c.ps], ...o });
const varsOf = (c, t) => c.vars.filter((v) => same(v.t, t));
const spend = () => --budget > 0;

function lit(t, c, d) {
  switch (t.k) {
    case "num": return numLit(); case "str": return strLit(); case "bool": return pick(["true", "false"]); case "big": return ri(9) + "n";
    case "rec": if (chance(0.7)) return `mk(${val(num, c, d - 1)}, ${val(str, c, d - 1)})`; return `{ id: ${val(num, c, d - 1)}, tag: ${val(str, c, d - 1)}${chance(0.3) ? `, n: ${val(num, c, d - 1)}` : ""} }`;
    case "shape": if (chance(0.7)) return chance(0.5) ? `mkA(${val(num, c, d - 1)})` : `mkB(${val(str, c, d - 1)})`; return chance(0.5) ? `{ kind: "a", a: ${val(num, c, d - 1)} }` : `{ kind: "b", b: ${val(str, c, d - 1)} }`;
    case "ns": return val(chance(0.5) ? num : str, c, d - 1);
    case "arr": if (chance(0.15)) return `([] as ${ty(t)})`; return `[${Array.from({ length: 1 + ri(3) }, () => val(t.e, c, d - 1)).join(", ")}]`;
    case "opt": return chance(0.35) ? `(undefined as ${ty(t)})` : val(t.e, c, d - 1);
    case "nul": return chance(0.35) ? `(null as ${ty(t)})` : val(t.e, c, d - 1);
    case "tup": return `[${t.es.map((e) => val(e, c, d - 1)).join(", ")}]`;
    case "box": return `new Box<${ty(t.e)}>(${val(t.e, c, d - 1)})`;
    case "map": return `new Map<string, ${ty(t.e)}>([["k", ${val(t.e, c, d - 1)}]])`;
  }
}
// an expression of type t
function val(t, c, d = 2) {
  if (d <= 0 || !spend()) { const v = varsOf(c, t); return v.length && chance(0.6) ? pick(v).n : lit(t, c, Math.max(d, 0)); }
  const o = [() => lit(t, c, d)];
  const v = varsOf(c, t); if (v.length) o.push(() => pick(v).n, () => pick(v).n);
  if (c.async) { o.push(() => aw(t, c, d), () => aw(t, c, d), () => aw(t, c, d)); }
  o.push(() => `(${val(bool, c, d - 1)} ? ${val(t, c, d - 1)} : ${val(t, c, d - 1)})`);
  o.push(() => `id<${ty(t)}>(${val(t, c, d - 1)})`);
  const rv = varsOf(c, rec), sv = varsOf(c, shape);
  switch (t.k) {
    case "num":
      o.push(() => `(${val(num, c, d - 1)} ${pick(["+", "-", "*"])} ${val(num, c, d - 1)})`, () => `next()`, () => `next()`, () => `${wrap(val(str, c, d - 1))}.length`);
      if (rv.length) o.push(() => `${pick(rv).n}.id`, () => `(${pick(rv).n}.n ?? ${val(num, c, d - 1)})`);
      { const a = c.vars.filter((v) => v.t.k === "arr"); if (a.length) o.push(() => `${pick(a).n}.length`); }
      break;
    case "str":
      o.push(() => `(${val(str, c, d - 1)} + ${val(str, c, d - 1)})`, () => "`<${" + val(pick([num, str, bool]), c, d - 1) + "}|${" + val(pick([num, str]), c, d - 1) + "}>`", () => `show(${val(anyT(), c, d - 1)})`);
      if (rv.length) o.push(() => `${pick(rv).n}.tag`);
      break;
    case "bool": o.push(() => `(${val(num, c, d - 1)} < ${val(num, c, d - 1)})`, () => `!${wrap(val(bool, c, d - 1))}`, () => `(${val(bool, c, d - 1)} ${pick(["&&", "||"])} ${val(bool, c, d - 1)})`); break;
    case "rec": if (rv.length) o.push(() => `{ ...${pick(rv).n}, id: ${val(num, c, d - 1)} }`, () => `Object.assign({}, ${pick(rv).n}, { tag: ${val(str, c, d - 1)} })`); break;
    case "arr": {
      o.push(() => `[...${wrap(val(t, c, d - 1))}, ${val(t.e, c, d - 1)}]`);
      if (c.async) o.push(() => `await Promise.all([${prom(t.e, c, d - 1)}, ${prom(t.e, c, d - 1)}])`, () => `await Promise.all(${wrap(val(t, c, d - 1))}.map(async (x${uid}, i) => { ${chance(0.5) ? `await sleepMs(${tms()}); ` : ""}return x${uid++}; }))`, () => `await collect<${ty(t.e)}>(${gen(t.e, c, d - 1)})`);
      break;
    }
    case "opt": case "nul": break;
    case "tup": if (c.async) o.push(() => `await Promise.all([${t.es.map((e) => prom(e, c, d - 1)).join(", ")}])`); break;
  }
  const bs = c.vars.filter((v) => v.t.k === "box" && same(v.t.e, t)); if (bs.length) o.push(() => `${pick(bs).n}.v`, () => `${pick(bs).n}.get()`);
  const ov = c.vars.filter((v) => (v.t.k === "opt" || v.t.k === "nul") && same(v.t.e, t)); if (ov.length) o.push(() => `(${pick(ov).n} ?? ${val(t, c, d - 1)})`);
  return pick(o)();
}
const wrap = (e) => (/^[\w.]+(\([^()]*\))?$/.test(e) && !/^\d/.test(e) ? e : `(${e})`);
const aw = (t, c, d) => `(await ${prom(t, c, d - 1)})`;
const tms = () => (G.micro ? 1 : pick([1, 5, 10, 15, 20, 25, 30]));
const err = (c, d) => pick([() => `new Error(${strLit()})`, () => `new Bad(${ri(9)}, ${strLit()})`, () => `new TypeError("t${ri(5)}")`, () => `new RangeError(${chance(0.5) ? strLit() : `"r" + next()`})`])();

function fn(params, rt, c, d, o = {}) { // an arrow; params [[name,type]]
  const isAsync = o.async ?? false;
  const cc = sub(c, { async: isAsync, gen: null, loop: false }); for (const [n, t] of params) cc.vars.push({ n, t });
  const h = `${isAsync ? "async " : ""}(${params.map(([n, t]) => (o.typed ? `${n}: ${ty(t)}` : n)).join(", ")})${o.typed || o.ret ? `: ${isAsync ? `Promise<${ty(rt)}>` : ty(rt)}` : ""} => `;
  if (chance(0.5)) { const e = val(rt, cc, d - 1); return h + (e.startsWith("{") ? `(${e})` : e); }
  return h + `{ ${log(cc, d - 1)} ${chance(0.25) ? `if (${val(bool, cc, d - 1)}) throw ${err(cc)}; ` : ""}return ${val(rt, cc, d - 1)}; }`;
}
const log = (c, d) => `log(${strLit().slice(0, -1)}#${uid++}"${chance(0.5) ? ", " + val(anyT(), sub(c, { async: false }), Math.min(d, 1)) : ""});`;

// an expression of type Promise<t>
function prom(t, c, d = 2) {
  const T = ty(t), D = d - 1;
  const pv = c.ps.filter((p) => same(p.t, t));
  if (d <= 0 || !spend()) { if (pv.length && chance(0.5)) return pick(pv).n; return pick([() => `Promise.resolve<${T}>(${lit(t, c, 0)})`, () => `later<${T}>(${tms()}, ${lit(t, c, 0)})`, () => `(async (): Promise<${T}> => ${paren(lit(t, c, 0))})()`])(); }
  const o = [
    () => `Promise.resolve<${T}>(${val(t, c, D)})`,
    () => `Promise.resolve(${prom(t, c, D)})`,
    () => `later<${T}>(${tms()}, ${val(t, c, D)})`,
    () => `fail<${T}>(${tms()}, ${err(c)}).catch((e: unknown) => { log("caught", show(e)); return ${val(t, sub(c, { async: false }), D)}; })`,
    () => `Promise.reject<${T}>(${err(c)}).catch(${fn([], t, c, D)})`,
    () => `(async (): Promise<${T}> => { ${block(c, D, t)} })()`,
    () => `(async (): Promise<${T}> => { ${block(c, D, t)} })()`,
    () => { const s = anyT(), n = name("v"); return `${prom(s, c, D)}.then(${fn([[n, s]], t, c, D, { async: chance(0.3) })})`; },
    () => { const s = anyT(), n = name("v"); return `${prom(s, c, D)}.then<${T}>((${n}) => ${prom(t, sub(c, { async: false, vars: [...c.vars, { n, t: s }] }), D)})`; },
    () => { const s = anyT(), n = name("v"); return `${chance(0.5) ? `fail<${ty(s)}>(${tms()}, ${err(c)})` : prom(s, c, D)}.then(${fn([[n, s]], t, c, D)}, (e: unknown): ${T} => { log("rej", show(e)); return ${val(t, sub(c, { async: false }), D)}; })`; },
    () => `${prom(t, c, D)}.finally(() => { ${log(c, D)} })`,
    () => `${prom(t, c, D)}.finally(async () => { await sleepMs(${tms()}); ${log(c, D)} })`,
    () => `${prom(t, c, D)}.catch((e: unknown): ${T} => { log("c", show(e)); return ${val(t, sub(c, { async: false }), D)}; })`,
    () => execu(t, c, D),
    () => execu(t, c, D),
    () => `Promise.race([${racers(t, c, D)}])`,
    () => `Promise.any([${racers(t, c, D)}${chance(0.6) ? `, fail<${T}>(${tms()}, ${err(c)})` : ""}])`,
    () => `Promise.race<${T}>([${racers(t, c, D)}, fail<${T}>(35, ${err(c)})])`,
    () => { const n = 2 + ri(2); return `Promise.all([${Array.from({ length: n }, () => prom(t, c, D)).join(", ")}]).then((all) => all[${ri(n)}])`; },
    () => { const s = anyT(); return `Promise.all([${prom(t, c, D)}, ${prom(s, c, D)}] as const).then(([x, y]) => { log("y", y); return x; })`; },
    () => `Promise.allSettled([${prom(t, c, D)}, fail<${T}>(${tms()}, ${err(c)})]).then((rs) => { for (const r of rs) log(r.status, r.status === "fulfilled" ? r.value : show(r.reason)); const r0 = rs[0]; if (r0.status === "rejected") throw r0.reason; return r0.value; })`,
    () => `new Svc<${T}>(${val(t, c, D)}).${pick(["get", "slow", "retry", "cached"])}()`,
    () => `retry<${T}>(${1 + ri(3)}, async (n: number): Promise<${T}> => { if (n < ${ri(4)}) throw ${err(c)}; return ${val(t, sub(c, { async: true, vars: [...c.vars, { n: "n", t: num }] }), D)}; })`,
    () => `first<${T}>(${gen(t, c, D)}, ${val(t, c, D)})`,
    () => `wr<${T}>(${val(t, c, D)}, ${tms()})`,
    () => `withSignal<${T}>(${tms()}, ${tms()}, ${val(t, c, D)})`,
  ];
  if (pv.length) o.push(() => pick(pv).n, () => pick(pv).n, () => pick(pv).n);
  if (chance(G.thenable)) o.push(() => `Promise.resolve<${T}>(new Lazy<${T}>(${val(t, c, D)}))`);
  return pick(o)();
}
const paren = (e) => (e.startsWith("{") ? `(${e})` : e);
const racers = (t, c, d) => Array.from({ length: 1 + ri(3) }, () => prom(t, c, d)).join(", ");
function execu(t, c, d) {
  const T = ty(t), cc = sub(c, { async: false, gen: null });
  const act = () => pick([() => `res(${val(t, cc, d)});`, () => `rej(${err(c)});`, () => `setTimeout(() => res(${val(t, cc, d)}), ${tms()});`, () => `setTimeout(() => rej(${err(c)}), ${tms()});`, () => `queueMicrotask(() => { ${log(cc, 1)} res(${val(t, cc, d)}); });`, () => log(cc, 1), () => `throw ${err(c)};`])();
  if (chance(0.15)) return `new Promise<${T}>((res) => { ${log(cc, 1)} res(${prom(t, cc, d)}); })`;
  const acts = Array.from({ length: 1 + ri(2) }, act).filter((a, i, all) => !a.startsWith("throw") || i === all.length - 1);
  return `new Promise<${T}>((res, rej) => { ${acts.join(" ")}${acts.at(-1).startsWith("throw") ? "" : ` setTimeout(() => res(${lit(t, cc, 0)}), 40);`} })`;
}
// an expression that is an AsyncGenerator<t> (or a sync iterable of promises)
function gen(t, c, d) {
  const T = ty(t);
  if (d <= 0 || !spend()) return `items<${T}>([${lit(t, c, 0)}, ${lit(t, c, 0)}], ${tms()})`;
  return pick([
    () => `items<${T}>([${val(t, c, d - 1)}, ${val(t, c, d - 1)}, ${val(t, c, d - 1)}], ${tms()})`,
    () => `(async function* (): AsyncGenerator<${T}> { ${genBody(t, c, d - 1)} })()`,
    () => `(async function* (): AsyncGenerator<${T}> { ${genBody(t, c, d - 1)} })()`,
    () => `mapGen<${T}, ${T}>(${gen(t, c, d - 1)}, ${fn([[name("g"), t]], t, c, d - 1, { async: chance(0.5) })})`,
    () => `take<${T}>(${gen(t, c, d - 1)}, ${ri(4)})`,
  ])();
}
function genBody(t, c, d) {
  const cc = sub(c, { async: true, gen: t, loop: false, ret: null });
  const n = 1 + ri(3); let s = "";
  for (let i = 0; i < n; i++) s += pick([
    () => `yield ${val(t, cc, d)}; `, () => `yield ${val(t, cc, d)}; `, () => stmt(cc, d) + " ",
    () => `yield* ${gen(t, c, d - 1)}; `,
    () => `try { yield ${val(t, cc, d)}; yield ${val(t, cc, d)}; } finally { ${log(cc, d)} ${chance(0.4) ? `await sleepMs(${tms()}); ` : ""}} `,
    () => `for (let i = 0; i < ${1 + ri(3)}; i++) { log("gi", i); yield ${val(t, cc, d)}; } `,
    () => `try { yield ${val(t, cc, d)}; throw ${err(cc)}; } catch (e) { log("ge", show(e)); yield ${val(t, cc, d)}; } `,
  ])();
  if (chance(0.12)) s += `throw ${err(cc)};`;
  return s;
}
// statements; ret: type returned (null: none)
function block(c, d, ret) {
  const cc = sub(c, { async: true, gen: null, loop: false, ret });
  let s = ""; const n = ri(3); for (let i = 0; i < n; i++) s += stmt(cc, d) + " ";
  if (ret) s += (chance(0.07) ? `if (${val(bool, cc, d)}) throw ${err(cc)}; ` : "") + `return ${chance(0.35) ? prom(ret, cc, d) : val(ret, cc, d)};`;
  return s;
}
function stmt(c, d) {
  if (d <= 0 || !spend()) return log(c, 1);
  const D = d - 1;
  const mut = c.vars.filter((v) => v.m);
  const inner = (o = {}) => { const cc = sub(c, o); let s = ""; for (let i = 0, n = 1 + ri(2); i < n; i++) s += stmt(cc, D) + " "; return s; };
  const o = [
    () => { const t = anyT(), n = name("a"), e = val(t, c, d); c.vars.push({ n, t }); return `const ${n}: ${ty(t)} = ${e};`; },
    () => { const t = anyT(), n = name("m"), e = val(t, c, d); c.vars.push({ n, t, m: 1 }); return `let ${n}: ${ty(t)} = ${e};`; },
    () => { const t = anyT(), n = name("p"), e = prom(t, c, d); c.ps.push({ n, t }); return `const ${n}: Promise<${ty(t)}> = ${e}; ${n}.catch(() => {});`; },
    () => { const t = anyT(), n = name("p"), e = prom(t, c, d); c.ps.push({ n, t }); return `const ${n} = ${e}; ${n}.catch(() => {});`; },
    () => { const t = anyT(), n = name("w"), e = prom(t, c, d); return `log("${n}", await ${e});`; },
    () => { const t = anyT(), n = name("w"), e = prom(t, c, d); return `log("${n}", await ${e});`; },
    () => log(c, d),
    () => `if (${val(bool, c, D)}) { ${inner()} } else { ${inner()} }`,
    () => { const n = name("i"); const cc = { vars: [...c.vars, { n, t: num }] }; return `for (let ${n} = 0; ${n} < ${1 + ri(3)}; ${n}++) { ${inner({ ...cc, loop: true })} }`; },
    () => { const t = base(), n = name("x"), g = gen(t, c, D); return `for await (const ${n} of ${g}) { log("${n}", ${n}); ${inner({ vars: [...c.vars, { n, t }], loop: true })} }`; },
    () => { const t = base(), n = name("x"); return `for await (const ${n} of [${prom(t, c, D)}, ${prom(t, c, D)}]) { ${inner({ vars: [...c.vars, { n, t }], loop: true })} }`; },
    () => { const t = base(), n = name("x"); return `for (const ${n} of ${wrap(val(arr(t), c, D))}) { ${inner({ vars: [...c.vars, { n, t }], loop: true })} }`; },
    () => `try { ${inner()}${chance(0.5) ? `throw ${err(c)}; ` : ""}} catch (e) { log("e", show(e)); ${inner()}}${chance(0.4) ? ` finally { ${log(c, D)} ${inner({ loop: false, nofin: 1 })}}` : ""}`,
    () => { const t = anyT(); return `try { log("t", await ${prom(t, c, D)}); } catch (e) { log("e", show(e)); } finally { ${log(c, D)} }`; },
    () => { const t = anyT(); return `try { await fail<${ty(t)}>(${tms()}, ${err(c)}); ${log(c, D)} } catch (e) { log("e", show(e)); }`; },
    () => { const n = name("f"), m = name("n"), t = anyT(); c.vars.push({ n: m, t: num, m: 1 }); return `let ${m} = 0; const ${n} = async (k: number): Promise<void> => { ${m} += k; await sleepMs(${tms()}); ${m} = ${m} * 2; }; await Promise.all([${n}(${val(num, c, D)}), ${n}(${val(num, c, D)})]); log("${m}", ${m});`; },
    () => { const n = name("fs"); return `const ${n}: (() => Promise<${ty(num)}>)[] = []; for (let i = 0; i < ${1 + ri(3)}; i++) { ${n}.push(async () => { await sleepMs(${tms()}); return i * ${numLit()}; }); } log("${n}", await Promise.all(${n}.map((f) => f())));`; },
    () => { const t = base(), n = name("q"); return `const ${n} = ${gen(t, c, D)}; { const r1 = ${n}.next(), r2 = ${n}.next(); const rs = await Promise.allSettled([r1, r2]); for (const r of rs) log("${n}", r.status === "fulfilled" ? [r.value.done === true, r.value.value] : show(r.reason)); } await ${n}.return(undefined);`; },
    () => { const t = base(), n = name("q"); return `const ${n} = ${gen(t, c, D)}; log("${n}", (await ${n}.next()).done); const r${n} = await ${n}.return(undefined); log("${n}", r${n}.done);`; },
    () => { const t = anyT(), n = name("o"); return `const ${n} = { x: ${val(t, c, D)}, y: ${val(num, c, D)}, get: async function (): Promise<${ty(t)}> { await null; return this.x; } }; log("${n}", await ${n}.get(), ${n}.y);`; },
    () => { const n = name("s"); return `const ${n} = new AbortController(); ${pick([`setTimeout(() => ${n}.abort(), ${tms()});`, `${n}.abort();`, `queueMicrotask(() => ${n}.abort());`])} ${pick([`await sleepMs(30);`, "await null;", "await Promise.resolve();"])} log("${n}", ${n}.signal.aborted); try { ${n}.signal.throwIfAborted(); log("no"); } catch (e) { log("e", show(e)); }`; },
    () => { const s = anyT(), t = base(), a = name("d"), b = name("d"); const e = `await Promise.all([${prom(s, c, D)}, ${prom(t, c, D)}])`; c.vars.push({ n: a, t: s }, { n: b, t }); return `const [${a}, ${b}] = ${e};`; },
    () => { const t = anyT(), n = name("h"); const e = val(t, c, D); return `const ${n}: ${ty(t)} | Promise<${ty(t)}> = ${val(bool, c, 1)} ? ${prom(t, c, D)} : ${e}; log("${n}", await ${n});`; },
  ];
  o.push(...more(c, d, D, inner)); if (G.any) { const a = anys(c, d, D, inner); o.push(...a, ...a, ...a); }
  if (mut.length) {
    const asg = () => { const v = pick(mut); return ["num", "str"].includes(v.t.k) && chance(0.6) ? `${v.n} += ${val(v.t, c, D)}; log("${v.n}", ${v.n});` : `${v.n} = ${val(v.t, c, D)}; log("${v.n}", ${v.n});`; };
    o.push(asg, asg, asg);
    const nv = mut.filter((v) => v.t.k === "opt" || v.t.k === "nul"); if (nv.length) o.push(() => { const v = pick(nv); return `${v.n} ??= ${val(v.t.e, c, D)}; log("${v.n}", ${v.n});`; });
    const rv = c.vars.filter((v) => v.t.k === "rec"); if (rv.length) o.push(() => `${pick(rv).n}.id += ${val(num, c, D)};`, () => `${pick(rv).n}.tag = ${val(str, c, D)};`);
  }
  const av = c.vars.filter((v) => v.t.k === "arr"); if (av.length) o.push(() => { const v = pick(av); return `${v.n}.push(${val(v.t.e, c, D)}); log("${v.n}", ${v.n});`; });
  if (c.loop) o.push(() => `if (${val(bool, c, 1)}) ${pick(["break", "continue"])};`);
  if (c.ret && !c.nofin) o.push(() => `if (${val(bool, c, 1)}) return ${val(c.ret, c, D)};`);
  if (c.ps.length) o.push(() => `log("s", await ${pick(c.ps).n});`, () => `log("s", await ${pick(c.ps).n});`);
  if (G.micro) o.push(() => `queueMicrotask(() => { ${log(c, 1)} });`, () => `setTimeout(() => { ${log(c, 1)} }, ${tms()});`, () => `void ${prom(num, c, D)}.then((z) => { log("z", z); }, (e: unknown) => { log("ze", show(e)); });`);
  return pick(o)();
}

// everyday shapes around await
function more(c, d, D, inner) {
  const V = (t) => val(t, c, D), P = (t) => prom(t, c, D), lp = (t, n) => ({ vars: [...c.vars, { n, t }], loop: true });
  return [
    () => { const n = name("ob"); return `const ${n} = { n: ${V(num)}, s: ${V(str)}, xs: [${V(num)}, ${V(num)}] }; const g${n} = async (): Promise<number> => { ${n}.n = 50; ${n}.s = "set"; ${n}.xs[0] = 9; await sleepMs(${tms()}); ${n}.n += 1; return 5; }; ${pick([`${n}.n += await g${n}();`, `${n}.n = ${n}.n + (await g${n}());`, `${n}.s += await g${n}();`, `${n}.xs[(await g${n}()) - 4] = await ${P(num)};`, `${n}.xs.push(${n}.n, await g${n}(), ${n}.n);`, `${n}.s = \`\${${n}.n} \${await g${n}()} \${${n}.n} \${${n}.xs[0]}\`;`])} console.log("${n}", ${n});`; },
    () => { const n = name("k"); return `let ${n} = ${V(num)}; const f${n} = async (): Promise<number> => { ${n} += 10; await null; ${n} *= 2; return 1; }; ${pick([`${n} += await f${n}();`, `${n} = ${n} - (await f${n}());`, `${n} = (await f${n}()) + ${n};`, `console.log(${n}, await f${n}(), ${n}++, await f${n}(), ${n});`, `[${n}] = [${n} + (await f${n}())];`])} console.log("${n}", ${n});`; },
    () => { const n = name("it"), t = base(); return `const ${n} = { [Symbol.asyncIterator](): AsyncIterator<${ty(t)}> { let i = 0; return { async next(): Promise<IteratorResult<${ty(t)}>> { await sleepMs(${tms()}); if (i++ < ${1 + ri(3)}) return { done: false, value: ${val(t, sub(c, { async: false }), 1)} }; return { done: true, value: undefined }; }, async return(): Promise<IteratorResult<${ty(t)}>> { console.log("${n} return"); return { done: true, value: undefined }; } }; } }; for await (const y of ${n}) { console.log("y", y); ${inner(lp(t, "y"))} }`; },
    () => { const n = name("wh"); return `let ${n} = 0; while (await later<boolean>(${tms()}, ${n} < ${1 + ri(3)})) { ${n}++; if (${n} > 5) break; ${inner(lp(num, n))} } console.log("${n}", ${n});`; },
    () => { const n = name("dw"); return `let ${n} = 0; do { ${n}++; ${inner(lp(num, n))} } while ((await ${P(num)}) > ${n} && ${n} < 3);`; },
    () => { const n = name("sw"); return `switch (await later<number>(${tms()}, ${ri(3)})) { case 0: console.log("${n}", await ${P(str)}); case 1: { ${inner()} break; } default: console.log("${n} d", ${V(str)}); }`; },
    () => { const n = name("ou"); return `${n}: for (const a of [1, 2, 3]) { for await (const b of items<number>([a, a * 2, ${numLit()}], ${tms()})) { if (b === ${1 + ri(4)}) ${pick(["continue", "break"])} ${n}; try { if (b > 3) ${pick(["continue", "break", "continue " + n, "break " + n])}; console.log(a, b); } finally { ${log(c, 1)} } } }`; },
    () => { const n = name("fi"), t = anyT(); return `const ${n} = async (z: number): Promise<${ty(t)}> => { try { if (z === 0) return ${V(t)}; if (z === 1) throw ${err(c)}; return await ${P(t)}; } catch (e) { console.log("${n}", show(e)); ${pick(["throw e;", `return ${V(t)};`, `throw ${err(c)};`])} } finally { await sleepMs(${tms()}); ${log(c, 1)} ${chance(0.2) ? `if (z === 2) throw ${err(c)};` : ""} } }; for (const r of await Promise.allSettled([${n}(0), ${n}(1), ${n}(2)])) console.log("${n}", r.status, r.status === "fulfilled" ? r.value : show(r.reason));`; },
    () => { const n = name("cl"); return `{ const lk = new Lock(); const out: string[] = []; await Promise.all([1, 2, 3].map((j) => lk.run(async () => { out.push("in" + j); await sleepMs(${tms()}); ${chance(0.4) ? `if (j === 2) { out.push("bad"); throw ${err(c)}; }` : ""} out.push("out" + j); return j; }).catch((e: unknown) => { out.push(show(e)); return -j; }))).then((r) => console.log("${n}", r)); console.log("${n}", out.join(",")); }`; },
    () => { const n = name("po"), t = base(); return `console.log("${n}", await pool<number, ${ty(t)}>([1, 2, 3, 4], ${1 + ri(3)}, async (q, j) => { await sleepMs(q % 2 ? ${tms()} : ${tms()}); ${chance(0.3) ? `if (j === 3) throw ${err(c)}; ` : ""}return ${val(t, sub(c, { async: true, vars: [...c.vars, { n: "q", t: num }] }), 1)}; }));`; },
    () => { const n = name("ch"), t = base(); return `{ const ch = new Chan<${ty(t)}>(); const rd = (async (): Promise<(${ty(t)})[]> => { const got: (${ty(t)})[] = []; for await (const y of ch) { got.push(y); if (got.length > 3) break; } return got; })(); ch.send(${V(t)}); await sleepMs(${tms()}); ch.send(${V(t)}); ch.send(${V(t)}); ch.close(); console.log("${n}", await rd); }`; },
    () => { const n = name("ti"); return `{ let n = 0; await new Promise<void>((r) => { const h = setInterval(() => { n++; console.log("${n}", n); if (n === ${1 + ri(3)}) { clearInterval(h); r(); } }, ${tms()}); }); const no = setTimeout(() => console.log("never"), 1); clearTimeout(no); }`; },
    () => { const n = name("dr"), t = anyT(); return `const ${n}: Base<${ty(t)}> = ${chance(0.7) ? "new Derived" : "new Base"}<${ty(t)}>(${V(t)}); console.log("${n}", await ${n}.load(${ri(2)}), ${n}.calls);`; },
    () => { const n = name("oc"); return `const ${n}: { f?: (x: number) => Promise<number>; r: Rec | null } = { ${chance(0.5) ? `f: async (x) => x + ${numLit()}, ` : ""}r: ${V(nul(rec))} }; console.log("${n}", await ${n}.f?.(${V(num)}), ${n}.r?.id ?? (await ${P(num)}), (await ${n}.f?.(1)) ?? "none");`; },
    () => { const n = name("re"); return `console.log("${n}", await [1, 2, 3].reduce<Promise<number>>(async (a, b) => (await a) ${pick(["+", "*", "-"])} (await later<number>(${tms()}, b)), Promise.resolve(${numLit()})));`; },
    () => { const n = name("dd"); return `const { u${n} = await ${P(num)}, w${n} }: { u${n}?: number; w${n}: string } = await later<{ u${n}?: number; w${n}: string }>(${tms()}, { ${chance(0.5) ? `u${n}: ${numLit()}, ` : ""}w${n}: ${V(str)} }); console.log("${n}", u${n}, w${n});`; },
    () => { const n = name("mp"), t = base(); return `const ${n} = new Map<string, Promise<${ty(t)}>>(); for (const k of ["a", "b", "a"]) { let p = ${n}.get(k); if (!p) { p = ${P(t)}; p.catch(() => {}); ${n}.set(k, p); } try { console.log("${n}", k, await p); } catch (e) { console.log("${n}", k, show(e)); } }`; },
    () => { const n = name("un"), t = base(); return `const ${n}: unknown = await ${P(t)}; console.log("${n}", typeof ${n}, show(${n}));`; },
    () => { const n = name("an"), t = anyT(); return `const ${n}: any = ${P(t)}; try { console.log("${n}", await ${n}); } catch (e) { console.log("${n}", show(e)); }`; },
    () => { const n = name("ex"); return `const ${n} = async (z: unknown): Promise<string> => { try { if (z) throw z; return "none"; } catch (e) { return e instanceof Bad ? "bad" + e.code : e instanceof Error ? e.name : typeof e; } }; console.log("${n}", await ${n}(${err(c)}), await ${n}(${V(pick([str, num, rec]))}), await ${n}(null));`; },
  ];
}
// values held as any or unknown on their way through async code
function anys(c, d, D, inner) {
  const V = (t) => val(t, c, D), P = (t) => prom(t, c, D), one = () => pick([rec, num, str, shape, arr(num), box(num), rec, rec]);
  const usev = (e, t) => { switch (t.k) { case "rec": return pick([`${e}.id`, `${e}.tag.length`, `{ ...${e} }`, `Object.keys(${e}).length`, e, `(${e} as Rec).id`]); case "num": return pick([`${e} + 1`, `${e} * 2`, `typeof ${e}`, `(${e} as number)`]); case "str": return pick([`${e}.length`, `${e} + "z"`, `${e}.toUpperCase()`, `(${e} as string)`]); case "shape": return pick([`${e}.kind`, e, `(${e} as Shape).kind`]); case "arr": return pick([`${e}.length`, `${e}[0]`, `[...${e}, 1]`, `${e}.map((q: any) => q * 2)`, e]); case "box": return pick([`${e}.v`, `${e}.get()`, `${e} instanceof Box`, e]); } };
  const mutv = (e, t) => { switch (t.k) { case "rec": return pick([`${e}.id = ${val(num, sub(c, { async: false }), 1)};`, `${e}.tag += "!";`, `${e}.id++;`]); case "arr": return pick([`${e}.push(${val(num, sub(c, { async: false }), 1)});`, `${e}[0] = 77;`]); case "box": return `${e}.v += 1;`; default: return ""; } };
  return [
    () => { const n = name("y"), t = one(), s = name("a"); const e0 = V(t); c.vars.push({ n: s, t }); return `const ${s}: ${ty(t)} = ${e0}; const ${n}: any = await Promise.resolve<any>(${s}); ${mutv(n, t)} console.log("${n}", ${usev(n, t)}, ${s}, ${n} === ${s});`; },
    () => { const n = name("y"), t = one(), s = name("a"); const e0 = V(t); c.vars.push({ n: s, t }); return `const ${s}: ${ty(t)} = ${e0}; const ${n}: unknown = await (async (): Promise<unknown> => ${s})(); const c${n} = ${n} as ${ty(t)}; ${mutv("c" + n, t)} console.log("${n}", ${usev("c" + n, t)}, ${s});`; },
    () => { const n = name("y"), t = one(); return `const ${n}: any = ${P(t)}; const t${n} = await ${n}.then((q: any) => { ${mutv("q", t)} return ${usev("q", t)}; }, (e: any) => e.message); console.log("${n}", t${n}); ${n}.catch(() => {});`; },
    () => { const n = name("api"), t = one(), u = one(); return `const ${n}: any = { st: ${V(t)}, get: async (k: number) => { await sleepMs(${tms()}); if (k > 1) throw ${err(c)}; return ${n}.st; }, sync: (k: any) => { if (k === 2) throw ${err(c)}; return ${val(u, sub(c, { async: false }), 1)}; }, p: ${P(u)}.catch(() => null) }; for (const k of [0, 1, 2]) { try { const r = await ${n}.${pick(["get", "get", "sync"])}(k); console.log("${n}", k, r); } catch (e) { console.log("${n}", show(e)); } } console.log("${n}", await ${n}.p, await Promise.all([${n}.get(0) as Promise<any>, ${n}.get(5).catch((e: any) => e.message) as Promise<any>]));`; },
    () => { const n = name("ya"), t = one(); return `const ${n}: Promise<any>[] = [${P(t)}, Promise.resolve<any>(${V(t)}), ${P(t)}]; try { const r: any = await Promise.${pick(["all", "race", "any", "allSettled"])}(${n}); console.log("${n}", r); } catch (e) { console.log("${n}", show(e)); }`; },
    () => { const n = name("yg"), t = one(); return `const ${n} = ${gen(t, c, D)}; let c${n} = 0; for await (const q0 of ${n}) { const q: any = q0; ${mutv("q", t)} console.log("${n}", ${usev("q", t)}); if (++c${n} > ${ri(3)}) break; }`; },
    () => { const n = name("yf"), t = one(); return `const ${n} = async (cb: any, x: any): Promise<any> => { const r = await cb(x); return r; }; console.log("${n}", await ${n}(async (q: ${ty(t)}) => { ${mutv("q", t)} return ${usev("q", t)}; }, ${V(t)}), await ${n}((q: any) => ${usev("q", t)}, ${V(t)}));`; },
    () => { const n = name("yr"), t = one(), s = name("a"); const e0 = V(t); c.vars.push({ n: s, t }); return `const ${s}: ${ty(t)} = ${e0}; const m${n} = new Map<string, any>([["k", ${s}], ["p", Promise.resolve(${s})]]); const ${n} = await m${n}.get("p"); ${mutv(n, t)} console.log("${n}", m${n}.get("k"), ${s}, ${n} === m${n}.get("k"), m${n}.get("zz"));`; },
    () => { const n = name("yc"); return `class C${n} { n = 0; o: any = { d: 1 }; async add(k: any): Promise<any> { this.n += k; await sleepMs(${tms()}); this.o.d += this.n; return this; } } const ${n}: any = new C${n}(); await (await ${n}.add(${V(num)})).add(2); ${n}.o.e = ${V(rec)}; console.log("${n}", ${n}.n, ${n}.o, await Promise.all([${n}.add(1) as Promise<any>, ${n}.add(1) as Promise<any>]).then((r: any[]) => r[0] === r[1]));`; },
    () => { const n = name("yt"), t = one(); return `try { const ${n}: any = await ${P(t)}; if (${V(bool)}) throw ${n}; throw { why: ${n}, code: 3 }; } catch (e: any) { console.log("${n}", e?.why ?? e, e?.code, typeof e); }`; },
    () => { const n = name("yp"); return `const ${n}: any = new Proxy({ id: 1 } as any, { get(t, k) { return k === "then" ? undefined : k in t ? t[k] : async (x: any) => String(k) + ":" + show(x); } }); console.log("${n}", (await ${n}).id, await ${n}.load(${V(num)}), await ${n}.save(${V(rec)}));`; },
    () => { const n = name("yj"), t = pick([rec, shape, arr(num)]); return `const ${n} = JSON.parse(JSON.stringify(await ${P(t)})) as ${ty(t)}; console.log("${n}", ${n});`; },
  ];
}
const PRE = fs.readFileSync(new URL("./prelude.ts", import.meta.url), "utf8");
export function program(seed) {
  S = seed * 7919 + 13; uid = 0; G = { any: process.env.ANY === '1', micro: seed % 3 === 0, thenable: 0 };
  const parts = []; const n = 1 + ri(3);
  const c0 = { vars: [], ps: [], async: false, gen: null, loop: false };
  for (let i = 0; i < n; i++) {
    budget = 25 + ri(50); const c = sub(c0, { async: true }); let s = "";
    for (let j = 0, m = 2 + ri(4); j < m; j++) s += "  " + stmt(c, 3) + "\n";
    parts.push(`async function t${i}(): Promise<void> {\n${s}}`);
  }
  // keep only the helpers the program uses
  const body = parts.join("\n") + `\nasync function main(): Promise<void> {\n${parts.map((_, i) => `  try { await t${i}(); } catch (e) { log("top${i}", show(e)); }\n`).join("")}  await sleepMs(60);\n  log("end");\n}\nmain();\n`;
  const defs = PRE.split("//--\n"); let keep = new Set(), text = body, more = true;
  while (more) { more = false; for (const f of defs) { if (keep.has(f)) continue; const nm = f.match(/(?:function\*?|class|type|interface|let) (\w+)/)[1]; if (new RegExp(`\\b${nm}\\b`).test(text)) { keep.add(f); text += f; more = true; } } }
  return (defs.filter((f) => keep.has(f) && !f.startsWith("function log")).join("") + body).replace(/(?<!\.)\blog\(/g, "console.log(");
}
if (process.argv[2]) { const [, , dir, a, n] = process.argv; fs.mkdirSync(dir, { recursive: true }); for (let s = +a; s < +a + +n; s++) fs.writeFileSync(`${dir}/p${s}.ts`, program(s)); }
