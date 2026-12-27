#!/usr/bin/env python3
"""dst.py <dir> <n> <seed>: an object with a string and a function, taken apart in a parameter list; is it whole afterwards?"""
import sys,random,os,itertools
out,n,seed=sys.argv[1],int(sys.argv[2]),int(sys.argv[3]); random.seed(seed)
TY={'ro':'type Addable = { readonly name: string; readonly first: (t: string) => string; readonly texts: boolean };',
 'rw':'type Addable = { name: string; first: (t: string) => string; texts: boolean };',
 'iface':'interface Addable { readonly name: string; readonly first: (t: string) => string; readonly texts: boolean }'}
SRC={ # the module's list, long names on the heap
 'const':'export const ADDABLE: Addable[] = [\n  { name: "background-of-a-long-name", first: (t) => t === "" ? GREY : `${t}.sunken`, texts: true },\n  { name: "ink", first: (t) => `${t}.text`, texts: false },\n  { name: "border-of-a-long-name-too", first: () => GREY, texts: true },\n];',
 'made':'function made(n: number): Addable { return { name: `made-by-a-call-and-long-${n}`, first: (t) => `${t}.${n}`, texts: n % 2 === 0 }; }\nexport const ADDABLE: Addable[] = [made(0), made(1), made(2)];',
 'mapped':'export const ADDABLE: Addable[] = ["background-of-a-long-name", "ink", "border-of-a-long-name-too"].map((s, i) => ({ name: s + "-" + i, first: (t: string) => t + s, texts: i !== 1 }));'}
PAR={ # signature, start of the body
 'par':('{ name, first }: Addable',''),
 'body':('a: Addable','const { name, first } = a;'),
 'ren':('{ name: called, first: begin }: Addable','const [name, first] = [called, begin];'),
 'rest':('{ name, ...rest }: Addable','const { first } = rest;'),
 'def':('{ name = "none", first }: Partial<Addable> & Addable',''),
 'one':('{ name }: Addable','const first = (t: string) => t + "!";'),
 'three':('{ name, first, texts }: Addable','if (texts) this.count.value += 1;'),
}
BODY={
 'pair':'const [field, key] = [`${STYLE}${name}`, `${mark} ${STYLE}${name}`];\n    this.said.push(field + "|" + key);\n    DO(() => { this.say(`${name}=${first(mark)}`); });',
 'tpl':'const key = `${mark} ${name}`;\n    this.now.set(key, `${name}: ${first(mark)}`);\n    DO(() => { this.say(name); });',
 'only':'DO(() => { this.say(name + first(mark)); });',
 'noclo':'this.say(`${mark} ${name} ${first(mark)}`);\n    this.now.set(name, first(mark));',
 'keep':'this.names.push(name);\n    DO(() => { this.say(name + first("k")); });',
 'obj':'this.steps.push({ says: name, show: (done) => { this.say(done ? name : first(name)); } });\n    this.steps[this.steps.length - 1].show(true);',
 'adding':'DO(() => { const s = this.adding(mark, name, first(mark)); s.show(true); this.steps.push(s); });',
 'back':'let step: Step | null = null;\n    take((last) => { step ??= this.adding(mark, name, first(mark)); if (!last) return false; step.show(true); return true; });',
}
DO={'free':'run','kept':'keep','inline':None}
CALL={
 'twice':'const a = ADDABLE[0];\ntuner.add(a);\ntuner.add(a);\nconsole.log(a.name);',
 'filter':'const more = ADDABLE.filter((a) => a.texts);\nconst presses = more.map((a) => ({ label: "Add " + a.name, press: () => tuner.add(a) }));\nfor (let k = 0; k < 2; k++) for (const p of presses) { p.press(); console.log(p.label); }',
 'click':'const more = ADDABLE.filter((a) => a.texts);\nconst presses = more.map((a) => <T>(e: T) => { tuner.add(a); });\nfor (const p of presses) p(1);\ntuner.mark = "b";\nfor (const p of presses) p(2);',
 'forof':'for (const a of ADDABLE) tuner.add(a);\nfor (const a of ADDABLE) tuner.add(a);',
 'each':'ADDABLE.forEach((a) => tuner.add(a));\nADDABLE.forEach((a) => { tuner.add(a); });',
 'index':'for (let i = 0; i < 6; i++) tuner.add(ADDABLE[i % 3]);',
 'two':'const mine = [ADDABLE[0]];\nconst yours = [ADDABLE[0], ...mine];\ntuner.add(mine[0]);\ntuner.add(yours[1]);\nconsole.log(yours[0].name, mine[0].name);',
 'fresh':'const f: Addable = { name: "fresh-and-long-enough-for-the-heap" + tuner.mark, first: (t) => t, texts: true };\nconst hold = [f];\ntuner.add(f);\ntuner.add(hold[0]);\nconsole.log(hold[0].name, f.name);',
 'find':'const pick = (w: string) => ADDABLE.find((a) => a.name.includes(w));\nconst p = pick("n");\nif (p !== undefined) { tuner.add(p); tuner.add(p); }\nconst q = pick("n");\nif (q !== undefined) tuner.add(q);',
 'field':'class Button { constructor(readonly a: Addable, readonly on: (a: Addable) => void) {} press() { this.on(this.a); } }\nconst bs = ADDABLE.map((a) => new Button(a, (x) => tuner.add(x)));\nfor (const b of bs) b.press();\nfor (const b of bs) b.press();',
 'later':'async function clicks(): Promise<void> { for (const a of ADDABLE) { await null; tuner.add(a); } for (const a of ADDABLE) { tuner.add(a); await null; } }\nclicks().then(() => console.log(ADDABLE.map((a) => a.name).join(), tuner.said.join("\\n")));',
}
def prog(ty,src,par,body,do,call):
    sig,first=PAR[par]; b=BODY[body]
    if do=='inline': b=b.replace('DO((','((').replace('DO(() => {','(() => {'); 
    b=b.replace('((() =>','(() =>') if False else b
    if do=='inline':
        import re
        b=re.sub(r'\(\(\) => \{(.*?)\}\);$',r'{ \1 }',b,flags=re.S|re.M) if '(() => {' in b else b
    else: b=b.replace('DO',DO[do])
    t='const GREY = "#808080";\nconst STYLE = "style.";\n'+TY[ty]+'\ntype Step = { says: string; show: (done: boolean) => void };\n'+SRC[src]+'\n'
    if 'run(' in b: t+='function run(make: () => void): void { make(); }\n'
    if 'keep(' in b: t+='const kept: (() => void)[] = [];\nfunction keep(make: () => void): void { kept.push(make); if (kept.length % 2 === 0) for (const k of kept) k(); }\n'
    if 'take(' in b: t+='function take(go: (last: boolean) => boolean): void { for (const last of [false, true]) if (go(last)) break; }\n'
    t+='class Tuner {\n  mark = "gallery";\n  readonly said: string[] = [];\n  readonly names: string[] = [];\n  readonly steps: Step[] = [];\n  readonly now: Map<string, string> = new Map<string, string>();\n  readonly count: { value: number } = { value: 0 };\n  say(s: string): void { this.said.push(s); }\n'
    if 'adding(' in b: t+='  adding(mark: string, name: string, value: string): Step {\n    const key = `${mark} ${name}`;\n    return { says: `${name} ${value} added`, show: (done) => { if (done) this.now.set(key, value); this.say(`${key} ${name} ${done}`); } };\n  }\n'
    t+=f'  add({sig}): void {{\n    {first}\n    const {{ mark }} = this;\n    {b}\n  }}\n}}\nconst tuner = new Tuner();\n{CALL[call]}\n'
    t+='console.log(ADDABLE.map((a) => a.name + a.first("z")).join());\nconsole.log(tuner.said.join("\\n"), tuner.names.join(), [...tuner.now.keys()].join(), tuner.steps.map((s) => s.says).join());\n'
    return t
os.makedirs(out,exist_ok=True); ix=open(out+'/index.txt','w')
L=list(itertools.product(TY,SRC,PAR,BODY,DO,CALL)); random.shuffle(L)
for k,c in enumerate(L[:n]):
    t=prog(*c); f=f'{out}/d{k:04d}'
    for e in('velt','mts'): open(f+'.'+e,'w').write(t)
    ix.write(f'd{k:04d} {" ".join(c)}\n')
print(n)
