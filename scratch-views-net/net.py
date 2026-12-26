# net.py: generated programs; R* are right, W* let the closure into what crosses
import random,itertools,os
random.seed(7); out='/home/user/build/r10/net/'
PRE='''import { channel } from "velt/sync";
import { installOnWorkers } from "velt/task";

const workers = installOnWorkers({ n: 1 });

class Tool {
  n = 0;
}

type Run = () => number;
type Undo = { run: Run };

class Held {
  data: unknown = null;
  more: any = null;
}

class Bad extends Error {
  code = "B";
}
'''
# value types of a record: the type and how a closure becomes one, and how it is called again
VT={'fn':('Run','{c}','{v}()'),'obj':('Undo','{{ run: {c} }}','{v}.run()'),'unk':('unknown','{c}','({v} as Run)()'),'any':('any','{c}','{v}()')}
CL={'chg':'() => (tool.n += 1)','read':'() => tool.n + 1'}
# places a closure is kept in, on its own task: (module code, code in main, expression that reads it)
def keep(place,vt,cl,key):
  T,mk,call=VT[vt]; c=mk.format(c=CL[cl]); rec=f'Record<string, {T}>'
  mod=''; code=''; v=None
  if place=='record': code=f'  const all: {rec} = {{}};\n  all["{key}"] = {c};\n'; v=f'all["{key}"]'
  if place=='computed': code=f'  const all: {rec} = {{}};\n  const key = ["{key[:2]}", "{key[2:]}"].join("");\n  all[key] = {c};\n'; v='all[key]'
  if place=='index': mod=f'type Bag = {{ [k: string]: {T} }};\n'; code=f'  const all: Bag = {{}};\n  all.{key} = {c};\n'; v=f'all.{key}'
  if place=='literal': code=f'  const all: {rec} = {{ {key}: {c} }};\n'; v=f'all["{key}"]'
  if place=='nested': code=f'  const all: Record<string, {rec}> = {{}};\n  all["in"] = {{}};\n  all["in"]["{key}"] = {c};\n'; v=f'all["in"]["{key}"]'
  if place=='assign': code=f'  const all: {rec} = {{}};\n  Object.assign(all, {{ {key}: {c} }});\n'; v=f'all["{key}"]'
  if place=='assignrec': code=f'  const from: {rec} = {{ {key}: {c} }};\n  const all: {rec} = {{}};\n  Object.assign(all, from);\n'; v=f'all["{key}"]'
  if place=='spread': code=f'  const from: {rec} = {{ {key}: {c} }};\n  const all: {rec} = {{ ...from }};\n'; v=f'all["{key}"]'
  if place=='forin': code=f'  const from: {rec} = {{ {key}: {c} }};\n  const all: {rec} = {{}};\n  for (const k in from) {{\n    all[k] = from[k];\n  }}\n'; v=f'all["{key}"]'
  if place=='object': code=f'  const all = {{ {key}: {c} }};\n'; v=f'all.{key}'
  if place=='class': mod=f'class Box {{\n  {key}: {T};\n  constructor(v: {T}) {{\n    this.{key} = v;\n  }}\n}}\n'; code=f'  const all = new Box({c});\n'; v=f'all.{key}'
  if place=='array': code=f'  const all: {T}[] = [{c}];\n'; v='all[0]'
  if place=='map': code=f'  const all = new Map<string, {T}>();\n  all.set("{key}", {c});\n'; v=f'all.get("{key}")!'
  if place=='const': mod=f'const ALL: {rec} = {{}};\n'; code=f'  ALL["{key}"] = {c};\n'; v=f'ALL["{key}"]'
  if place=='constlit': mod=f'const tool = new Tool();\nconst ALL: {rec} = {{ {key}: {c} }};\n'; code=None; v=f'ALL["{key}"]'
  if place=='constblock': mod=f'const tool = new Tool();\nconst BASE: {rec} = {{ {key}: {c} }};\nconst ALL: {rec} = {{ ...BASE, other: {c} }};\n'; code=None; v=f'ALL["{key}"]'
  if place=='static': mod=f'const tool = new Tool();\nclass Reg {{\n  static all: {rec} = {{ {key}: {c} }};\n}}\n'; code=None; v=f'Reg.all["{key}"]'
  if place=='field': mod=f'const tool = new Tool();\nclass Reg {{\n  all: {rec} = {{ {key}: {c} }};\n}}\n'; code='  const reg = new Reg();\n'; v=f'reg.all["{key}"]'; return mod,code,call.format(v=v),False
  if place=='default': mod=f'function added(c: {T}, all: {rec} = {{ zero: c }}): {rec} {{\n  all["{key}"] = c;\n  return all;\n}}\n'; code=f'  const all = added({c});\n'; v=f'all["{key}"]'
  if place=='generic': mod='function put<V>(r: Record<string, V>, k: string, v: V): void {\n  r[k] = v;\n}\n'; code=f'  const all: {rec} = {{}};\n  put<{T}>(all, "{key}", {c});\n'; v=f'all["{key}"]'
  return mod,(code or ''),call.format(v=v),code is not None
PL='record computed index literal nested assign assignrec spread forin object class array map const constlit constblock static field default generic'.split()
# what crosses beside it: (made, sent expression type, read in the other task)
CR={'heldun':('  const e = new Held();\n  e.data = "t";\n','Held','`${e.data as string}`'),'heldany':('  const e = new Held();\n  e.more = "t";\n','Held','`${e.more}`'),
'err':('  const e = new Bad("m");\n','Bad','e.message'),'errcause':('  const e = new Bad("m", { cause: "why" });\n','Bad','`${e.message} ${e.cause as string}`'),
'plainerr':('  const e = new Error("m");\n  e.cause = "why";\n','Error','`${e.message} ${e.cause as string}`')}
def cross(how,T,read):
  if how=='channel': return f'  const line = channel<{T}>(1);\n  const other = spawn(async () => {{\n    const e = (await line.receive())!;\n    return {read};\n  }});\n  await line.send(e);\n  const got = await other;\n',''
  if how=='spawn': return '  const got = await spawn(taken(e));\n',f'async function taken(e: {T}): Promise<string> {{\n  await null;\n  return {read};\n}}\n'
  if how=='spawnOn': return f'  const pending = later(e);\n  const got = await workers.spawnOn(0, async (x) => {{\n    const e = await pending;\n    return {read};\n  }});\n',f'async function later(e: {T}): Promise<{T}> {{\n  await null;\n  return e;\n}}\n'
  if how=='promise': return f'  const {{ promise, resolve }} = Promise.withResolvers<{T}>();\n  const other = spawn(async () => {{\n    const e = await promise;\n    return {read};\n  }});\n  resolve(e);\n  const got = await other;\n',''
HOW=['channel','spawn','spawnOn','promise']
def cast(k,vt):
  T=VT[vt][0]
  return {'none':'','same':f'  const src: any = {{ a: 1 }};\n  const seen = src as Record<string, {T}>;\n  console.log(Object.keys(seen).length);\n' if vt!='x' else '',
  'num':'  const src: any = { a: 1 };\n  const seen = src as Record<string, number>;\n  seen["a"] = 2;\n  console.log(seen["a"]);\n',
  'unk':'  const src: any = { a: 1 };\n  const seen = src as Record<string, unknown>;\n  seen["a"] = 2;\n  console.log(seen["a"] as number);\n',
  'as':'  try {\n    throw new Bad("x");\n  } catch (e) {\n    console.log((e as Bad).code);\n  }\n',
  'num_as':'  const src: any = { a: 1 };\n  (src as Record<string, number>)["a"] = 2;\n  try {\n    throw new Bad("x");\n  } catch (e) {\n    console.log((e as Bad).code);\n  }\n'}[k]
CAST=['none','same','num','unk','as','num_as']
def right(place,vt,cl,cr,how,ca,key):
  mod,code,call,local=keep(place,vt,cl,key); made,T,read=CR[cr]; send,fns=cross(how,T,read)
  tool='  const tool = new Tool();\n' if 'const tool' not in mod else ''
  return PRE+mod+fns+'\nasync function main() {\n'+tool+code+cast(ca,vt)+made+send+f'  console.log(got, {call}, tool.n);\n'+'}\n\nawait main();\n'
R=list(itertools.product(PL,VT,CL,CR,HOW,CAST,['data','cause','some'])); random.shuffle(R)
# every pair (place, value type) twice at least, then at random
sel=[];n={}
for x in R:
  k=(x[0],x[1]); 
  if n.get(k,0)<5: n[k]=n.get(k,0)+1; sel.append(x)
for i,x in enumerate(sel): open(out+f'R{i:03d}_'+'_'.join(x)+'.velt','w').write(right(*x))
# WRONG: ways into field `data`/`cause` of what crosses
W={'view':'  (e as any as Record<string, unknown>)["{k}"] = f;\n','viewvar':'  const view = e as any as Record<string, unknown>;\n  view.{k} = f;\n','viewany':'  const view = e as any as Record<string, any>;\n  view["{k}"] = f;\n',
'viewfn':'  const view = e as any as Record<string, Run>;\n  view["{k}"] = f;\n','index':'  const view = e as any as { [k: string]: unknown };\n  view["{k}"] = f;\n','assign':'  Object.assign(e as any as Record<string, unknown>, { {k}: f });\n',
'assignrec':'  const from: Record<string, unknown> = { {k}: f };\n  const view = e as any as Record<string, unknown>;\n  Object.assign(view, from);\n','assignspread':'  const from: Record<string, unknown> = { {k}: f };\n  const view = e as any as Record<string, unknown>;\n  Object.assign(view, { ...from });\n',
'forin':'  const from: any = { {k}: f };\n  const view = e as any as Record<string, unknown>;\n  for (const k in from) {\n    view[k] = from[k];\n  }\n','fromany':'  const from: any = { {k}: f };\n  const view = e as any as Record<string, unknown>;\n  view["{k}"] = from.{k};\n',
'nested':'  const o: any = { in: e };\n  const all = o as Record<string, Record<string, unknown>>;\n  all["in"]["{k}"] = f;\n','any':'  (e as any).{k} = f;\n','anykey':'  const key: string = ["{k}"].join("");\n  (e as any)[key] = f;\n','direct':'  e.{k} = f;\n','reflect':'  Reflect.set(e, "{k}", f);\n',
'generic':'  const view = e as any as Record<string, unknown>;\n  put<unknown>(view, "{k}", f);\n','own':'  const view = e as any as Record<string, unknown>;\n  putOne(view, f);\n','frommap':'  const m = new Map<string, unknown>([["{k}", f]]);\n  const view = e as any as Record<string, unknown>;\n  for (const [k, x] of m) {\n    view[k] = x;\n  }\n',
'fromrec':'  const all: Record<string, unknown> = {};\n  all["a"] = f;\n  const view = e as any as Record<string, unknown>;\n  view["{k}"] = all["a"];\n','fromrecany':'  const all: Record<string, any> = { a: f };\n  const view = e as any as Record<string, any>;\n  view["{k}"] = all["a"];\n','fromarray':'  const all: unknown[] = [f];\n  const view = e as any as Record<string, unknown>;\n  view["{k}"] = all[0];\n',
'fromfield':'  const all: { x: unknown } = { x: f };\n  const view = e as any as Record<string, unknown>;\n  view["{k}"] = all.x;\n','fromclass':'  const all = new Held();\n  all.more = f;\n  const view = e as any as Record<string, unknown>;\n  view["{k}"] = all.more;\n',
'proxy':'  const p: any = new Proxy(e as any, {});\n  p.{k} = f;\n','static':'  Reg.view = e as any as Record<string, unknown>;\n  Reg.view["{k}"] = f;\n','default':'  putDefault(f, e as any as Record<string, unknown>);\n','undo':'  const view = e as any as Record<string, Undo>;\n  view["{k}"] = { run: f };\n','undounk':'  const view = e as any as Record<string, unknown>;\n  view["{k}"] = { run: f };\n'}
helpers='''function put<V>(r: Record<string, V>, k: string, v: V): void {
  r[k] = v;
}
function putOne(r: Record<string, unknown>, v: unknown): void {
  r["KEY"] = v;
}
function putDefault(v: unknown, r: Record<string, unknown> = {}): void {
  r["KEY"] = v;
}
class Reg {
  static view: Record<string, unknown> = {};
}
'''
i=0
for w in W:
  for cr,k in [('heldun','data'),('errcause','cause'),('plainerr','cause')]:
    for cl in CL:
      hs=random.sample(HOW,2) if cl=='chg' else random.sample(HOW,1)
      for how in hs:
        for ca in random.sample(['none','as','unk'],1 if cl=='read' else 2):
          made,T,_=CR[cr]; c='e.data' if k=='data' else 'e.cause'
          call=f'(({c} as any).run ?? {c})()' if w in('undo','undounk') else f'({c} as Run)()'
          send,fns=cross(how,T,'`${'+call+'}`')
          h=helpers.replace('KEY',k); 
          src=PRE+h+fns+'\nasync function main() {\n  const tool = new Tool();\n  const f: Run = '+CL[cl]+';\n'+cast(ca,'unk')+made+W[w].replace('{k}',k)+send+'  console.log(got, tool.n);\n}\n\nawait main();\n'
          open(out+f'W{i:03d}_{w}_{cr}_{cl}_{how}_{ca}.velt','w').write(src); i+=1
print(len(sel),i)
