#!/usr/bin/env python3
"""asy.py <dir> <n> <seed>: an async loop takes the rows of a module constant apart; the rows are read afterwards"""
import sys,random,os,itertools
out,n,seed=sys.argv[1],int(sys.argv[2]),int(sys.argv[3]); random.seed(seed)
ROWS='''export type Addable = { readonly name: string; readonly first: (theme: string) => string; readonly texts: boolean };
const GREY = "#808080";
export const ADDABLE: Addable[] = [
  { name: "background", first: (t) => t === "" ? GREY : `${t}.sunken`, texts: true },
  { name: "a-name-that-is-longer-than-a-short-one", first: (t) => t === "" ? "#000000" : `${t}.text`, texts: true },
  { name: "padding", first: () => "4", texts: false },
];
'''
OF={'all':'ADDABLE','filter':'ADDABLE.filter((a) => a.name !== "none")','fn':'rowsOf(k)','param':'all','spread':'[...ADDABLE]','slice':'ADDABLE.slice(0, 2)','sorted':'[...ADDABLE].sort((a, b) => a.name < b.name ? -1 : 1)','held':'page.rows','map':'ADDABLE.map((a) => a)','iter':'ADDABLE.values()','cond':'k === 0 ? ADDABLE : ADDABLE.filter((a) => a.texts)','lit':'[ADDABLE[0], ADDABLE[1]]'}
TAKE={'pat':('const { name, first } of','',''),'body':('const a of','const { name, first } = a;',''),'let':('const a of','let name = a.name; let first = a.first;',''),'only':('const { name } of','const first = (t: string) => t;',''),'renamed':('const { name: called, first: begin } of','const name = called, first = begin;',''),'three':('const { name, first, texts } of','if (texts) seen.push("t");','')}
BODY={
 'awaits':'await tick(); seen.push(name); await page.press(`Add ${name}`); seen.push(name + first("t")); await tick(); seen.push(`${name}.`); await tick();',
 'closures':'const put = () => { page.set(name, first("t")); }; const back = () => { page.set(name, ""); };\n    put(); await tick(); seen.push(name); await page.press(name); back(); await tick(); seen.push(page.get(name) + name);',
 'steps':'const step = { says: name, put: () => page.set(name, first("t")), back: () => page.set(name, "") };\n    page.steps.push(step); await tick(); step.put(); await page.press(step.says); step.back(); await tick(); seen.push(name);',
 'spawned':'const done = (async () => { await tick(); return name + first("s"); })(); await tick(); seen.push(await done); seen.push(name);',
 'try':'try { await page.press(name); if (name === "padding") throw new Error(name); await tick(); seen.push(name); } catch (e) { seen.push((e as Error).message); } finally { await tick(); page.set(name, "f"); }',
 'skip':'if (name === "padding") continue; await page.press(name); const v = first(name); await tick(); seen.push(v); if (v === "never") break;',
 'all':'const both = await Promise.all([page.press(name), page.press(first("t"))]); seen.push(both.join()); await tick(); seen.push(name);',
 'nested':'for (const t of ["x", ""]) { await page.press(name + t); const want = first(t); await tick(); seen.push(`${name}=${want}`); }',
}
AFTER={
 'add':'const more = ADDABLE.filter((a) => a.texts);\n  const presses = more.map((a) => ({ label: "Add " + a.name, press: () => page.add(a) }));\n  for (const p of presses) { p.press(); seen.push(p.label); }',
 'read':'for (const a of ADDABLE) seen.push(a.name + a.first("q"));',
 'again':'await walk(0); for (const { name } of ADDABLE) seen.push(name);',
 'click':'const press = ADDABLE.map((a) => async () => { await tick(); page.add(a); await tick(); });\n  for (const p of press) await p();',
}
ANY={'typed':'','any':'const looked: any = ADDABLE; seen.push(String(looked[0].name));','proxy':'const view = new Proxy(ADDABLE[0], { get: (t: any, k: any) => t[k] }); seen.push(view.name);','json':'seen.push(JSON.stringify(ADDABLE));'}
def prog(o,t,b,a,y):
    pat,first,_=TAKE[t]; s=ROWS
    s+='const seen: string[] = [];\nasync function tick(): Promise<void> { await Promise.resolve(); }\n'
    s+='''class Page {
  readonly rows: Addable[] = ADDABLE;
  readonly steps: { says: string; put: () => void; back: () => void }[] = [];
  readonly #now: Map<string, string> = new Map<string, string>();
  async press(label: string): Promise<string> { await tick(); this.#now.set("last", label); return label; }
  set(name: string, v: string): void { this.#now.set(name, v); }
  get(name: string): string { return this.#now.get(name) ?? "?"; }
  add({ name, first }: Addable): void {
    const [field, key] = [`style.${name}`, `mark style.${name}`];
    this.#now.set(key, first("theme"));
    [1].forEach(() => { this.#now.set(field, name); });
    seen.push(key + "=" + field);
  }
}
'''
    if o=='fn': s+='function rowsOf(k: number): Addable[] { return k === 0 ? ADDABLE : ADDABLE.filter((a) => a.texts); }\n'
    s+='const page = new Page();\n'
    sig='k: number, all: Addable[] = ADDABLE' if o=='param' else 'k: number'
    s+=f'async function walk({sig}): Promise<void> {{\n  if (k > 9) return;\n  for ({pat} {OF[o]}) {{\n    {first}\n    {BODY[b]}\n  }}\n}}\n'
    s+=f'async function main() {{\n  {ANY[y]}\n  await walk(0);\n  seen.push("--" + ADDABLE.map((a) => a.name).join());\n  {AFTER[a]}\n  await walk(1);\n  console.log(seen.join("\\n"));\n  console.log(ADDABLE.map((a) => a.name + a.first("z")).join());\n}}\nmain();\n'
    return s
os.makedirs(out,exist_ok=True); ix=open(out+'/index.txt','w')
L=list(itertools.product(OF,TAKE,BODY,AFTER,ANY)); random.shuffle(L)
for k,c in enumerate(L[:n]):
    t=prog(*c); f=f'{out}/a{k:04d}'
    for e in('velt','mts'): open(f+'.'+e,'w').write(t)
    ix.write(f'a{k:04d} {" ".join(c)}\n')
