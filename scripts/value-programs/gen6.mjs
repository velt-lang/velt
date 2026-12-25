// groups of a match in expressions, variables and literals
export function gen(seed) {
  let s = (seed * 2654435761 + 60606) >>> 0;
  const rnd = () => { s = (s + 0x6d2b79f5) >>> 0; let t = s; t = Math.imul(t ^ (t >>> 15), t | 1); t ^= t + Math.imul(t ^ (t >>> 7), t | 61); return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
  const ri = (n) => Math.floor(rnd() * n), pick = (a) => a[ri(a.length)], chance = (p) => rnd() < p;
  const many = (lo, hi, f) => Array.from({ length: lo + ri(hi - lo + 1) }, (_, i) => f(i));
  const RE = [["/(\\w+)(?:=(\\d*))?(;)?/", 3, ['"a=1;"', '"b"', '"c="', '"d=2"']], ["/(a)|(b)|(c*)/", 3, ['"a"', '"b"', '"cc"', '"x"']], ["/(x*)(y)?(z{0,1})/", 3, ['"xy"', '"z"', '""', '"yy"']], ["/((\\d)?-)?(\\w)/", 3, ['"1-a"', '"-b"', '"c"']], ["/^(\\d+)\\.(\\d+)(?:-(\\w+))?$/", 3, ['"1.2-rc"', '"1.2"']]];
  const stmts = [];
  const body = () => {
    const L = []; let id = 0; const vars = []; const [re, n, ins] = pick(RE);
    L.push(`const m = ${re}.exec(${pick(ins)})!;`);
    const lets = new Set();
    const atom = () => vars.length && chance(0.5) ? pick(vars) : `m[${1 + ri(n)}]`;
    const ex = (d) => d <= 0 || chance(0.35) ? atom() : pick([() => `(${ex(d - 1)} ?? ${ex(d - 1)})`, () => `(${ex(d - 1)} || ${ex(d - 1)})`, () => `(${ex(d - 1)} && ${ex(d - 1)})`, () => `(${cond()} ? ${ex(d - 1)} : ${ex(d - 1)})`, () => `(${ex(d - 1)} ?? "D")`, () => `(${ex(d - 1)} || "E")`])();
    const cond = () => pick([() => `${atom()} === undefined`, () => `${atom()} !== undefined`, () => `${atom()} == null`, () => `!${atom()}`, () => `${atom()}`, () => `${atom()} === ${pick(['""', '"a"', '"1"'])}`, () => `typeof ${atom()} === "string"`, () => `${atom()} === ${atom()}`])();
    const show = () => pick([() => `log(${ex(2)});`, () => `log(\`\${${ex(1)}}\`);`, () => `log("v" + ${atom()});`, () => `log(JSON.stringify({ a: ${ex(1)}, b: ${atom()} }));`, () => `log(JSON.stringify([${ex(1)}, ${atom()}]));`, () => `log(dflt(${atom()}));`, () => `log(opt(${atom()}));`, () => `log(typeof ${atom()});`, () => `log(${cond()});`, () => `log((() => ${pick(vars.filter((v) => !lets.has(v)).concat(["m[1]"]))} ?? "cap")());`])();
    for (let i = 0; i < 9 + ri(8); i++) {
      L.push(pick([
        () => { const v = `v${id++}`; const l = chance(0.4); if (l) lets.add(v); const e = ex(l ? 0 : 2); L.push(`${l ? "let" : "const"} ${v} = ${l && !/^m\[/.test(e) ? `m[${1 + ri(n)}]` : e};`); vars.push(v); return ""; },
        () => { const v = `v${id++}`; L.push(`const [, ${v}${chance(0.3) ? ' = "P"' : ""}, w${v}] = m;`); vars.push(v, `w${v}`); return ""; },
        () => { const ls = [...lets]; if (!ls.length) return ""; const v = pick(ls); return pick([() => `${v} = ${ex(1)};`, () => `if (${cond()}) ${v} = ${ex(1)};`, () => `${v} ??= ${ex(1)};`, () => `${v} ||= ${ex(1)};`, () => `${v} = "T";`, () => `for (let i = 1; i <= ${n}; i++) { ${v} = m[i]${chance(0.5) ? ' ?? "L"' : ""}; log(${v}); }`])(); },
        () => `if (${cond()}) { ${show()} } else { ${show()} }`,
        () => { const o = `o${id++}`; return `const ${o} = { p: ${ex(1)}, q: [${atom()}, ${ex(1)}] }; log(JSON.stringify(${o})); log(${o}.p ?? "op"); log(${o}.q[0] === undefined);`; },
        () => `switch (${atom()}) { case "": log("empty"); break; case "1": log("one"); break; default: log("def"); }`,
        show, show, show,
      ])());
    }
    for (const v of vars) L.push(`log(${v} ?? "none");`);
    return L.filter(Boolean).join("\n  ");
  };
  for (let i = 0; i < 8; i++) stmts.push(`function f${i}(): void {\n  const out: string[] = [];\n  const log = (x: unknown): void => { out.push(String(x)); };\n  ${body()}\n  p(${i}, out.join(" "));\n}`);
  return { src: stmts, head: 'const dflt = (x = "dd"): string => "<" + x + ">";\nconst opt = (x?: string): string => (x === undefined ? "no" : "yes" + x);\n' };
}
export const PRE = `function p(id: number, s: string): void { console.log("#" + id + " " + s); }
function run(id: number, f: () => void): void { try { f(); } catch (e) { console.log("#" + id + " threw " + (e instanceof Error ? e.name : "other")); } }
`;
export function program(seed, skip = new Set()) {
  const g = gen(seed); const keep = g.src.map((x, i) => [x, i]).filter(([, i]) => !skip.has(i));
  return PRE + g.head + keep.map(([x, i]) => `// #${i}\n${x}`).join("\n") + "\n// #end\n" + keep.map(([, i]) => `run(${i}, f${i});`).join("\n") + "\n";
}
