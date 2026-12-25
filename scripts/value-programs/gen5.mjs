// structurally overlapping object types: values given from one to another, changed through one name and read through another
export function gen(seed) {
  let s = (seed * 2654435761 + 31337) >>> 0;
  const rnd = () => { s = (s + 0x6d2b79f5) >>> 0; let t = s; t = Math.imul(t ^ (t >>> 15), t | 1); t ^= t + Math.imul(t ^ (t >>> 7), t | 61); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
  const ri = (n) => Math.floor(rnd() * n), pick = (a) => a[ri(a.length)], chance = (p) => rnd() < p;
  const many = (lo, hi, f) => Array.from({ length: lo + ri(hi - lo + 1) }, (_, i) => f(i));
  const num = () => pick(["0", "1", "2", "3", "7", "-1", "10", "0.5"]), str = () => pick(['"a"', '"b"', '"xy"', '""']);
  // fields: name -> kind, one kind per name in a program, so types that share a name are compatible in it
  const KIND = { a: "number", b: "number", c: "string", d: "string", l: "number[]", n: "{ x: number; y?: number }", f: "(k: number) => number", o: '"on" | "off"', u: "number | string", z: "boolean | null", m: "Map<string, number>", s: "string[]" };
  const names = Object.keys(KIND);
  const val = (k) => ({ number: num, string: str, "number[]": () => `[${many(0, 3, num).join(", ")}]`, "{ x: number; y?: number }": () => `{ x: ${num()}${chance(0.4) ? `, y: ${num()}` : ""} }`, "(k: number) => number": () => `(k) => k + ${num()}`, '"on" | "off"': () => pick(['"on"', '"off"']), "number | string": () => pick([num, str])(), "boolean | null": () => pick(["true", "false", "null"]), "Map<string, number>": () => `new Map([["k", ${num()}]])`, "string[]": () => `[${many(0, 2, str).join(", ")}]` }[KIND[k]]());
  const base = many(4, 7, () => pick(names)).filter((x, i, a) => a.indexOf(x) === i);
  const OPT = Object.fromEntries(names.map((k) => [k, chance(0.45)])), alike = chance(0.95);
  const types = many(3, 6, (i) => { if (alike) { const fs = [...base]; if (i > 2 && fs.length > 2) fs.pop(); return { name: `T${i}`, fields: fs.map((f) => ({ f, opt: OPT[f], ro: false })), how: pick(["interface", "interface", "type"]) }; } const fs = base.filter(() => chance(0.75)); if (!fs.length) fs.push(base[0]); return { name: `T${i}`, fields: (chance(0.3) ? fs.reverse() : fs).map((f) => ({ f, opt: chance(0.35), ro: chance(0.12) })), how: pick(["interface", "interface", "type"]) }; });
  const decl = types.map((t) => { const b = t.fields.map((x) => `${x.ro ? "readonly " : ""}${x.f}${x.opt ? "?" : ""}: ${KIND[x.f]}`).join("; "); return t.how === "interface" ? `interface ${t.name} { ${b} }` : `type ${t.name} = { ${b} };`; }).join("\n");
  const has = (t, f) => t.fields.find((x) => x.f === f);
  // TypeScript: from fits to when every field of `to` is in `from` (not optional where `to` needs it), or `to` has it optional and `from` lacks it (weak types need one in common)
  const fits = (from, to) => (!alike || from.fields.length === to.fields.length) && to.fields.every((x) => { const y = has(from, x.f); return y ? x.opt || !y.opt : x.opt; }) && to.fields.some((x) => has(from, x.f));
  const lit = (t) => { let fs = t.fields.filter((x) => !x.opt || chance(0.5)); if (chance(0.3)) fs = [...fs].reverse(); return `{ ${fs.map((x) => `${x.f}: ${val(x.f)}`).join(", ")} }`; };
  const stmts = [];
  const body = () => {
    const vars = []; const L = []; let id = 0; const V = (t, e, kw = "const") => { const n = `v${id++}`; L.push(`${kw} ${n}: ${t.name} = ${e};`); vars.push({ n, t }); return n; };
    const show = (v) => pick([() => `log(JSON.stringify(${v.n}));`, () => `log(Object.keys(${v.n}).join());`, () => { const x = pick(v.t.fields); return `log(${rd(v, x)});`; }, () => { const x = pick(v.t.fields); return `log("${x.f}" in ${v.n});`; }, () => `for (const k in ${v.n}) log(k);`])();
    const rd = (v, x) => { const e = `${v.n}.${x.f}`, q = x.opt ? "?" : ""; return { number: () => `${e}${x.opt ? " ?? -9" : ""}`, string: () => `${e}${q}.length`, "number[]": () => `${e}${q}.join("+")`, "{ x: number; y?: number }": () => `${e}${q}.x`, "(k: number) => number": () => x.opt ? `${e}?.(2)` : `${e}(2)`, "Map<string, number>": () => `${e}${q}.get("k")`, "string[]": () => `${e}${q}.length` }[KIND[x.f]]?.() ?? e; };
    const wr = (v) => { const xs = v.t.fields.filter((x) => !x.ro || !/number$|string$|"/.test(KIND[x.f])); if (!xs.length) return ""; const x = pick(xs); const e = `${v.n}.${x.f}`; const deep = { "number[]": () => `${e}${x.opt ? "?" : ""}.push(${num()});`, "{ x: number; y?: number }": () => x.opt ? `if (${e}) ${e}.${pick(["x", "y"])} = ${num()};` : `${e}.${pick(["x", "y"])} = ${num()};`, "Map<string, number>": () => `${e}${x.opt ? "?" : ""}.set("k", ${num()});`, "string[]": () => `${e}${x.opt ? "?" : ""}.push(${str()});` }[KIND[x.f]]; if (deep && (x.ro || chance(0.6))) return deep(); if (x.ro) return ""; if (x.opt && chance(0.25)) return `delete ${e};`; return `${e} = ${val(x.f)};`; };
    for (let i = 0; i < 2 + ri(2); i++) { const t = pick(types); V(t, lit(t)); }
    for (let i = 0; i < 6 + ri(8); i++) {
      const v = pick(vars); const to = types.filter((t) => fits(v.t, t));
      L.push(pick([
        () => { if (!to.length) return ""; const t = pick(to); V(t, v.n); return ""; }, () => { if (!to.length) return ""; const t = pick(to); V(t, v.n); return ""; },
        () => wr(v), () => wr(v), () => wr(v), () => show(v), () => show(v),
        () => { if (!to.length) return ""; const t = pick(to); const a = `p${id++}`; const w = wr({ n: a, t }); return `((${a}: ${t.name}): void => { ${w} })(${v.n});`; },
        () => { const t = pick(types); if (!fits(v.t, t)) return ""; V(t, `{ ...${v.n} }`); return ""; },
        () => { const o = vars.filter((w) => w.t === v.t && w !== v); if (!o.length) return ""; const w = pick(o); return `log(${v.n} === ${w.n});`; },
        () => { const t = v.t; const k = `a${id++}`; L.push(`const ${k}: ${t.name}[] = [${v.n}, ${lit(t)}];`); const w = wr({ n: "e", t }); return `for (const e of ${k}) { ${w} } log(${k}.map((e) => JSON.stringify(e)).join("/"));`; },
        () => { if (!to.length) return ""; const t = pick(to); const k = `h${id++}`; const w = wr({ n: `${k}.item`, t }); return `const ${k}: { item: ${t.name} } = { item: ${v.n} }; ${w}`; },
        () => { if (!to.length) return ""; const t = pick(to); const k = `g${id++}`; return `const ${k} = (): ${t.name} => ${v.n}; ${wr({ n: `${k}()`, t })}`; },
        () => { const k = `x${id++}`; return `const ${k}: any = ${v.n}; log(JSON.stringify(${k}));`; },
        () => { const t = v.t; const x = pick(t.fields); if (x.ro) return ""; return `Object.assign(${v.n}, { ${x.f}: ${val(x.f)}${KIND[x.f].startsWith('"') ? " as const" : ""} });`.replace(/\(k\) =>/, "(k: number) =>"); },
      ])());
    }
    for (const v of vars) L.push(`log(JSON.stringify(${v.n}));`);
    return L.filter(Boolean).join("\n  ");
  };
  for (let i = 0; i < 6; i++) stmts.push(`function f${i}(): void {\n  const out: string[] = [];\n  const log = (x: unknown): void => { out.push(String(x)); };\n  ${body()}\n  p(${i}, out.join(" "));\n}`);
  return { src: stmts, head: decl + "\n" };
}
export const PRE = `function p(id: number, s: string): void { console.log("#" + id + " " + s); }
function run(id: number, f: () => void): void { try { f(); } catch (e) { console.log("#" + id + " threw " + (e instanceof Error ? e.name : "other")); } }
`;
export function program(seed, skip = new Set()) {
  const g = gen(seed); const keep = g.src.map((x, i) => [x, i]).filter(([, i]) => !skip.has(i));
  return PRE + g.head + keep.map(([x, i]) => `// #${i}\n${x}`).join("\n") + "\n// #end\n" + keep.map(([, i]) => `run(${i}, f${i});`).join("\n") + "\n";
}
