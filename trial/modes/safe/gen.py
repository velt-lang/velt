import itertools
HEAD='''class Item { text: string; constructor(t: string) { this.text = t; } }
class C { n: number = 0; part: Item | null; items: Item[] = []; h: H | null = null;
  constructor(t: string) { this.part = new Item(t + "p"); for (let i = 0; i < 4; i++) { this.items.push(new Item(t + i)); } } }
class H { c: C; m: number = 0; constructor(c: C) { this.c = c; } }
function fill(k: number): number { let s = 0; for (let i = 0; i < 50; i++) { const it = new Item("junk" + i + k); s += it.text.length; } return s; }
'''
def prog(change, held, keep, go2, call, a=False):
  A='async ' if a else ''; W='await ' if a else ''; P=(lambda t: f'Promise<{t}>') if a else (lambda t:t)
  T='await tick(); ' if a else ''
  F={'read':f'{A}function read(c: C, k: number): {P("number")} {{ c.n += 1; {change} {T}const f = fill(k); return k > 0 ? {W}step(c, k - 1) + f * 0 : c.n; }}',
  'step':f'{A}function step(c: C, k: number): {P("number")} {{ {keep} return c.h ? {W}again(c.h, k) : 0; }}',
  'go':go2.replace('ASYNC ',A).replace('AWAIT ',W).replace('RET',P('string'))}
  F['step']=F['step']+f'\n{A}function again(h: H, k: number): {P("number")} {{ const s = {W}{call.replace("H","h").replace("K","k")}; return s.length; }}'
  tick='async function tick(): Promise<void> { await new Promise<void>((r) => setTimeout(r, 0)); }\n' if a else ''
  main=f'''const h = new H(new C("a" + 1)); h.c.h = h;
{A}function main1(){": Promise<void>" if a else ""} {{ console.log({W}{call.replace("H","h").replace("K","2")}); console.log(h.c.n, h.c.items.length, held.length); }}
{W}main1();
'''
  return F,lambda order: HEAD+tick+held+'\n'+'\n'.join(F[x] for x in order)+'\n'+main
HC='const held: C[] = [];'; KC='held.push(c);'
HF='const held: (() => number)[] = [];'; KF='held.push(() => c.n);'
GO='ASYNC function go(h: H, o: H, k: number): RET { const before = o.c.part; const n = AWAIT read(h.c, k); return n + " " + (before ? before.text : "none") + " " + (o.c.part ? o.c.part.text : "gone") + " " + o.c.items.length; }'
GI='ASYNC function go(h: H, e: Item, k: number): RET { const n = AWAIT read(h.c, k); return n + " " + e.text; }'
GA='ASYNC function go(h: H, xs: Item[], k: number): RET { let s = ""; const n = AWAIT read(h.c, k); for (const x of xs) { s += x.text.length; } return n + " " + s + " " + xs.length; }'
P={
'replace':('c.part = new Item("new" + k);',HC,KC,GO,'go(H, H, K)'),
'drop':('c.part = null;',HC,KC,GO,'go(H, H, K)'),
'element':('c.items = []; c.items.push(new Item("only" + k));',HC,KC,GI,'go(H, H.c.items[0], K)'),
'grow':('for (let i = 0; i < 300; i++) { c.items.push(new Item("g" + i)); }',HC,KC,GA,'go(H, H.c.items, K)'),
'pop':('c.items.pop(); c.items.push(new Item("q" + k));',HC,KC,GI,'go(H, H.c.items[H.c.items.length - 1], K)'),
'closure':('c.part = new Item("new" + k); c.items.pop();',HF,KF,GO,'go(H, H, K)'),
}
for n,(ch,h,k,g,call) in P.items():
  for a in (False,True):
    F,mk=prog(ch,h,k,g,call,a)
    for i,o in enumerate(itertools.permutations(F)): open(f'{n}{"_async" if a else ""}.{i}.ts','w').write(mk(o))
  F,mk=prog(ch,h,'',g,call,False)
  if n in('replace','grow'): open(f'red_{n}.0.ts','w').write(mk(('read','step','go')))
