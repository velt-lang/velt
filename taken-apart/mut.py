#!/usr/bin/env python3
"""mut.py <dir> <n> <seed>: variants of base.ts, each with a random half of the changes"""
import sys,random,os
out,n,seed=sys.argv[1],int(sys.argv[2]),int(sys.argv[3]); random.seed(seed)
base=open('/home/user/w/wr/base.ts').read()
M=[
 ('nodestr-now','[this.text, this.tags, this.code] = [text, tags, code];','this.text = text; this.tags = tags; this.code = code;'),
 ('destr-ctor','this.tags = tags;\n    this.ids','({ tags: this.tags } = { tags });\n    this.ids'),
 ('ifnull','step ??= make();','if (step === null) step = make();'),
 ('plainstep','let step: Step | null = null;\n    this.#take','let step: Step | null = make();\n    this.#take'),
 ('assignfromto','[from, to] = [stands, `${stands} ${name}=${value}`];','from = stands; to = `${stands} ${name}=${value}`;'),
 ('nospread','[mark, ...this.#sources.constants(mark)]','[mark].concat(this.#sources.constants(mark))'),
 ('nochain','this.#sources.tag(m)?.fields ?? []','(this.#sources.tag(m) === null ? [] : this.#sources.tag(m)!.fields)'),
 ('norows','const { rows } = t;','const rows = t.rows;'),
 ('noover','const v = this.values[i];\n      return `${n}:${v instanceof Themed ? (v as Themed).role : v}`;','return `${n}:${typeof this.values[i]}`;'),
 ('string-values','readonly values: any[] = [];','readonly values: unknown[] = [];'),
 ('kindstr','const kind: Kind = locked ? "other" : kindNow(f.value.kind, text);','const kind: Kind = kindNow(f.value.kind, text);'),
 ('nowhy','const { why } = step.write(true);','const why = step.write(true).why;'),
 ('fortwo','for (const last of [false, true]) {\n      if (go(last)) break;\n    }','if (!go(false)) go(true);'),
 ('turnfirst','if (!last && this.#tries % 2 === 1) return false;','if (!last) return false;'),
 ('noturn','if (!last && this.#tries % 2 === 1) return false;',''),
 ('getnull','this.#files.get("f") ?? null','this.#files.get("f")! as Known | null'),
 ('files-field','k.now(lines.join("\\n"));','k.now(lines.join("\\n"), read(lines.join("\\n")));'),
 ('iter','(t.name === "new" ? own.next().value : old.next().value) ?? ""','(t.name === "new" ? ids[0] : old.next().value) ?? ""'),
 ('some','if (m !== mark && all.some((r) => r.name === f.name)) continue;',''),
 ('ofkeep','const { of } = f.value;','const of = f.value.of;'),
 ('indexcopy','return i < 0 ? null : k.tags[i];','if (i < 0) return null; const t = k.tags[i]; return t;'),
 ('findloop','this.#sources.tag(mark)?.fields.find((f) => f.name === name) ?? null','(() => { for (const f of this.#sources.tag(mark)?.fields ?? []) if (f.name === name) return f; return null; })()'),
 ('nothemed','value.startsWith("t.") ? new Themed(value.slice(2)) : value','value'),
 ('privs','readonly #sources: Sources;','#sources: Sources;'),
 ('madefn','const made = step ?? this.#adding(mark, name, first("t"));','let made = step; made ??= this.#adding(mark, name, first("t"));'),
 ('signalobj','signal<number>(0)','{ value: 0 }'),
 ('undoelse','''        } else {
          this.#now.delete(key);
          this.#stood.delete(key);
          this.#outs.add(key);
        }''','''        }'''),
 ('nostood','this.#stood.set(key, value);\n',''),
 ('splitline','lines[i] = `${k.tags[i].name} ${is}`;','lines.splice(i, 1, `${k.tags[i].name} ${is}`);'),
 ('notext-now','return this.#now.get(`${mark} ${name}`) ?? this.#written(mark, name);','return this.#written(mark, name);'),
 ('mainfn','const sources = new Sources(','function main() {\nconst sources = new Sources('),
 ('noputs','sources.put("+1", "new a=1");\n','' ),
 ('noundo','tuner.undo();\nconsole.log(tuner.turn, drawn(tuner));\n',''),
 ('nooverlog',', "|", overs.shown()',''),
 ('nothemes',', themes: tags.map((t) => t.name) };',', themes: [] };'),
]
os.makedirs(out,exist_ok=True); ix=open(out+'/index.txt','w')
for m in M: assert m[1] in base,m[0]
for k in range(n):
    p=random.choice([.1,.3,.5]); s=base; used=[]
    for nm,a,b in M:
        if k==0 or random.random()>p: continue
        if a not in s: continue
        s=s.replace(a,b); used.append(nm)
        if nm=='mainfn': s+='}\nmain();\n'
    f=f'{out}/v{k:04d}'
    for e in('velt','mts'): open(f+'.'+e,'w').write(s)
    ix.write(f'v{k:04d} {" ".join(used)}\n')
