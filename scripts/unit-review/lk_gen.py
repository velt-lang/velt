import os
H='import { %s } from "lib";\nconst m = new Mutex<Shop>(new Shop());\nconst out: Item[] = [];\n'
END='out[0].n = 9;\nconsole.log(first(m), out[0].n);\n'
RW='import { Item, %s, Shop } from "lib";\nconst m = new RwLock<Shop>(new Shop());\nconst out: Item[] = [];\n'
P={
'pass':H%'first, Item, Shop, under'+'under(m, (v) => {\n  out.push(v.items[0]);\n});\n'+END,
'pass2':H%'first, Item, Shop, under2'+'under2(m, (v) => {\n  out.push(v.items[0]);\n});\n'+END,
'wrap':H%'first, Item, Shop, wrapped'+'wrapped(m, (v) => {\n  out.push(v.items[0]);\n});\n'+END,
'gives':H%'first, gives, Item, Shop'+'gives(m, (v) => out.push(v.items[0]));\nout.push(gives(m, (v) => v.items[0]));\n'+END,
'in':H%'first, Item, Shop, under'+'const it = new Item(5);\nunder(m, (v) => {\n  v.last = it;\n});\nit.n = 7;\nconsole.log(first(m), it.n, out.length);\n',
'put':H%'first, Item, put, Shop'+'const it = new Item(5);\nput(m, it);\nit.n = 7;\nconsole.log(first(m), it.n, out.length);\n',
'door':H%'Door, first, Item, Shop'+'new Door(m, (v) => {\n  out.push(v.items[0]);\n}).open();\n'+END,
'door2':H%'Door, first, Item, Shop'+'new Door(m, (v) => {\n  out.push(v.items[0]);\n}).openWrapped();\n'+END,
'room':H%'first, Item, Room, Shop'+'const r = new Room();\nr.enter((v) => {\n  out.push(v.items[0]);\n});\nout[0].n = 9;\nconsole.log(first(r.m), out[0].n, first(m));\n',
'later':H%'first, Item, later, Shop'+'await later(m, (v) => {\n  out.push(v.items[0]);\n});\n'+END,
'storer':H%'first, Item, Shop, storer'+'m.with(storer(out));\n'+END,
'storer2':H%'first, Item, Shop, storer, under'+'under(m, storer(out));\n'+END,
'named':H%'first, Item, Shop, under'+'function take(v: Shop): void {\n  v.n += 1;\n}\nunder(m, take);\nconsole.log(first(m), out.length);\n',
'asyncpass':H%'first, Item, Shop, under'+'under(m, async (v) => {\n  await sleep(1);\n  v.n += 1;\n});\nconsole.log(first(m), out.length);\n',
'promise':H%'first, Item, Shop, under'+'async function slow(v: Shop): Promise<void> {\n  await sleep(1);\n  v.n += 1;\n}\nunder(m, (v) => {\n  slow(v);\n});\nconsole.log(first(m), out.length);\n',
'promisewrap':H%'first, Item, Shop, wrapped'+'async function slow(v: Shop): Promise<void> {\n  await sleep(1);\n  v.n += 1;\n}\nwrapped(m, (v) => {\n  slow(v);\n});\nconsole.log(first(m), out.length);\n',
'promisegives':H%'first, gives, Item, Shop'+'async function slow(v: Shop): Promise<number> {\n  await sleep(1);\n  return v.n;\n}\nconsole.log(await gives(m, (v) => slow(v)), first(m), out.length);\n',
'read':RW%'peek'+'console.log(peek(m, out));\nout[0].n = 9;\nconsole.log(peek(m, out), out[0].n);\n',
'write':RW%'peek, writes'+'writes(m, (v) => out.push(v.items[0]));\nout[0].n = 9;\nconsole.log(peek(m, []), out[0].n);\n',
}
S='let calls = 0;\nfunction hit(): number {\n  calls += 1;\n  return calls;\n}\n'
def st(name,imp,cls,use): P[name]='import { %s } from "lib";\n'%imp+S+cls+'const m = new Mutex<Shop>(new Shop());\n'+use
for fn in ['under','under2','wrapped']: st('state_'+fn,f'Shop, {fn}','',f'{fn}(m, (v) => {{\n  v.n = hit();\n}});\nconsole.log(calls);\n')
st('state_door','Door, Shop','','new Door(m, (v) => {\n  v.n = hit();\n}).openWrapped();\nconsole.log(calls);\n')
st('state_later','later, Shop','','console.log(await later(m, (v) => {\n  v.n = hit();\n}));\n')
st('state_num','num, Shop','class A {\n  valueOf(): number {\n    return hit();\n  }\n}\n','console.log(num(m, new A()));\n')
st('state_each','each, Shop','class A {\n  a = 1;\n}\nconst lit = {\n  get a(): number {\n    return hit();\n  },\n};\n','console.log(each(m, new A()), each(m, lit));\n')
st('state_keyed','keyed, Shop','class A {\n  get a(): number {\n    return hit();\n  }\n}\n','console.log(keyed(m, new A(), "a"));\n')
st('state_helped','helped, Shop','class A {\n  toString(): string {\n    return `x${hit()}`;\n  }\n}\n','console.log(helped(m, new A()));\n')
st('state_field','helped, Shop','','console.log(helped(m, { toString: () => `x${hit()}` }));\n')
st('state_peek','peekAny, Shop','class A {\n  toString(): string {\n    return `x${hit()}`;\n  }\n}\n','console.log(peekAny(new RwLock<Shop>(new Shop()), new A()));\n')
D='class D {\n  [Symbol.dispose](): void {\n    hit();\n  }\n}\n'
P['state_drop']='import { drop, Slot } from "lib";\n'+S+D+'const s = new Slot();\ns.held = new D();\nconst m = new Mutex<Slot>(s);\ndrop(m);\nconsole.log(calls);\n'
P['state_dropT']='import { dropT } from "lib";\n'+S+D+'const m = new Mutex<D[]>([new D()]);\ndropT(m);\nconsole.log(calls);\n'
os.makedirs('p',exist_ok=True)
for k,v in P.items(): open(f'p/{k}.velt','w').write(v)
print(len(P))
import re
Q={}
for k,v in P.items():
    if k.startswith('state_'): continue
    h,_,rest=v.partition('\n'); fns=re.findall(r'(?:async )?function \w+\(.*?\n}\n',rest,re.S)
    for f in fns: rest=rest.replace(f,'')
    Q[k+'_m']=h+'\n'+''.join(fns)+'async function run() {\n'+''.join('  '+l+'\n' for l in rest.rstrip('\n').split('\n'))+'}\nawait run();\n'
A='import { %s } from "lib";\n'
def m(k,imp,body): Q[k+'_m']=A%imp+'async function run() {\n'+body+'}\nawait run();\n'
M='  const m = new Mutex<Shop>(new Shop());\n  const out: Item[] = [];\n'; E2='  out[0].n = 9;\n  console.log(first(m), out[0].n);\n'
m('storerTwice','first, Item, Shop, storer',M+'  const f = storer(out);\n  m.with(f);\n  m.with(storer(out));\n'+E2)
m('storerCond','first, Item, Shop, storer',M+'  const f = out.length == 0 ? storer(out) : (v: Shop) => {\n    v.n = 1;\n  };\n  m.with(f);\n'+E2)
for k,v in Q.items(): open(f'p/{k}.velt','w').write(v)
print(len(Q))
