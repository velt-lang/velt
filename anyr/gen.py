W={
"a regular expression's subclass printed":'''class Word extends RegExp { constructor(s: string) { super(s, "g"); } }
const w = new Word("a+");
console.log(w, new RegExp("b", "i"));
console.log(w.exec("caat")?.[0], w.lastIndex);''',
"a subclass reached only behind an any":'''class Word extends RegExp { constructor(s: string) { super(s); } }
function make(): any { return new Word("a+"); }
const w = make();
console.log(w);
console.log(w.test("caat"), w instanceof RegExp, w.constructor.name);''',
"lastIndex through an any":'''const re = /a/g;
const v: any = re;
v.lastIndex = "2";
console.log(re.exec("aabab")?.index, re.lastIndex, v.lastIndex);
v.lastIndex = null;
console.log(re.exec("aabab")?.index);''',
"lastIndex of a number":'''const re = /a(b*)/g;
re.lastIndex = 1;
console.log(re.exec("abab")?.index, re.lastIndex);
re.lastIndex = 0;
console.log(re.exec("abab")?.[1], re.lastIndex);
re.lastIndex -= 1;
re.lastIndex++;
console.log(re.lastIndex, (re.lastIndex = 3), re.lastIndex);
const n: number = 2.5;
re.lastIndex = n;
console.log(re.exec("abab")?.index);''',
"lastIndex of an any":'''const re = /a/g;
const at: any = "1";
re.lastIndex = at;
console.log(re.exec("aab")?.index);
const from: unknown = 1;
re.lastIndex = from as number;
console.log(re.exec("aab")?.index);''',
"a subclass's lastIndex set":'''class Word extends RegExp { constructor(s: string) { super(s, "g"); } skip(n: number) { this.lastIndex = n; } }
const w = new Word("a");
w.skip(1);
console.log(w.exec("aab")?.index);
const r: RegExp = w;
r.lastIndex = 0;
console.log(w.exec("aab")?.index);''',
"a regular expression in an any":'''const xs: any[] = [/a(b)/, 1];
console.log(xs, String(xs[0]), xs[0].source);
console.log("ab".replace(xs[0], "$1"));''',
"a record's view copied":'''const o: any = { a: 1, b: "x" };
const r = o as Record<string, any>;
const c = { ...r };
r["a"] = 2;
console.log(c, o.a, Object.assign({}, r));''',
"a class instance as a record":'''class P { x = 1; y = 2; }
const o: any = new P();
const r = o as Record<string, number>;
const c: Record<string, number> = { ...r };
c["x"] = 5;
console.log(o.x, c, Object.keys(r));''',
"a record's view as JSON":'''const o: any = { a: 1, b: [true, null] };
const r = o as Record<string, any>;
o.a = 3;
console.log(JSON.stringify(r), JSON.stringify({ r }));''',
"a record reached only behind an any":'''function make(): any { const r: Record<string, number> = { a: 1 }; r["b"] = 2; return r; }
const v = make();
v.c = 3;
console.log(v, { ...v }, Object.keys(v).join());''',
"a record's view of a parsed object":'''const r = JSON.parse('{"a":{"b":1}}') as Record<string, any>;
const c = { ...r, d: 2 };
r["a"].b = 7;
console.log(JSON.stringify(c), "d" in r);''',
"a view read by a function of records":'''function sum(r: Record<string, number>): number { let n = 0; for (const k in r) n += r[k]; return n; }
const o: any = { a: 1, b: 2 };
console.log(sum(o as Record<string, number>), sum({ c: 4 }));''',
}
import subprocess,json,os
out=[]
for k,s in W.items():
    open('w.ts','w').write(s+'\n')
    p=subprocess.run(['node','--experimental-strip-types','--no-warnings','w.ts'],capture_output=True,text=True)
    if p.returncode: print('NODE',k,p.stderr[:400])
    out.append((k,s,p.stdout)); 
json.dump(out,open('ways.json','w'))
for k,s,o in out: print('##',k); print(o,end='')
