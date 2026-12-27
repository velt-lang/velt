S='let calls = 0;\nfunction hit(): number {\n  calls += 1;\n  return calls;\n}\n'
STR='class A {\n  toString(): string {\n    return `x${hit()}`;\n  }\n}\n'
T={ # name: (lib code, import, program)
'nested':('export function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => {\n    const g = () => `${x}`;\n    return g() + v.n;\n  });\n}\n',STR),
'field':('class H {\n  f: () => string;\n  constructor(x: any) {\n    this.f = () => `${x}`;\n  }\n}\nexport function f(m: Mutex<B>, x: any): string {\n  const h = new H(x);\n  return m.with((v) => h.f() + v.n);\n}\n',STR),
'iface':('interface Shown {\n  show(): string;\n}\nclass Sh implements Shown {\n  constructor(private x: any) {}\n  show(): string {\n    return `${this.x}`;\n  }\n}\nexport function f(m: Mutex<B>, x: any): string {\n  const s: Shown = new Sh(x);\n  return m.with((v) => s.show() + v.n);\n}\n',STR),
'virt':('class P {\n  show(x: any): string {\n    return "p";\n  }\n}\nclass Q extends P {\n  override show(x: any): string {\n    return `${x}`;\n  }\n}\nexport function f(m: Mutex<B>, x: any): string {\n  const s: P = m.with((v) => v.n) > 100 ? new P() : new Q();\n  return m.with((v) => s.show(x) + v.n);\n}\n',STR),
'sort':('export function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => [2, 1].sort((a, b) => a - b + `${x}`.length * 0).join() + v.n);\n}\n',STR),
'const':('const show = (x: any): string => `${x}`;\nexport function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => show(x) + v.n);\n}\n',STR),
'getter':('class G {\n  constructor(private x: any) {}\n  get text(): string {\n    return `${this.x}`;\n  }\n}\nexport function f(m: Mutex<B>, x: any): string {\n  const g = new G(x);\n  return m.with((v) => g.text + v.n);\n}\n',STR),
'deflt':('function d(x: any, s: string = `${x}`): string {\n  return s;\n}\nexport function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => d(x) + v.n);\n}\n',STR),
'initf':('let last: any = null;\nclass I {\n  s: string = `${last}`;\n}\nexport function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => new I().s + v.n);\n}\n',STR),
'gen':('function* g(x: any) {\n  yield `${x}`;\n}\nexport function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => [...g(x)].join() + v.n);\n}\n',STR),
'inner':('export function f(m: Mutex<B>, x: any): string {\n  const o = new Mutex<B>(new B());\n  return m.with((v) => o.with((w) => `${x}` + w.n) + v.n);\n}\n',STR),
'async':('export async function g(m: Mutex<B>, x: any): Promise<string> {\n  await sleep(1);\n  return m.with((v) => `${x}` + v.n);\n}\nexport function f(m: Mutex<B>, x: any): string {\n  return "none";\n}\n',STR),
'generic':('export function f<T>(m: Mutex<B>, x: T): string {\n  return m.with((v) => show(x) + v.n);\n}\nfunction show<T>(x: T): string {\n  return [x].join();\n}\n',STR),
'json':('export function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => JSON.stringify({ a: [x] }) + v.n);\n}\n','class A {\n  toJSON(): number {\n    return hit();\n  }\n}\n'),
'entries':('export function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => Object.entries(x).join() + v.n);\n}\n','class A {\n  a: any = { toString: () => `x${hit()}` };\n}\n'),
'print':('export function f(m: Mutex<B>, x: any): string {\n  m.with((v) => {\n    console.log(x);\n  });\n  return "";\n}\n','class A {\n  [Symbol.for("nodejs.util.inspect.custom")](): string {\n    return `x${hit()}`;\n  }\n}\n'),
'cmp':('export function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => (x > 0 ? "y" : "n") + v.n);\n}\n','class A {\n  valueOf(): number {\n    return hit();\n  }\n}\n'),
'eq':('export function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => (x == 1 ? "y" : "n") + v.n);\n}\n','class A {\n  valueOf(): number {\n    return hit();\n  }\n}\n'),
'iter':('export function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => {\n    let n = 0;\n    for (const y of x) {\n      n += 1;\n    }\n    return `${n}${v.n}`;\n  });\n}\n','class A {\n  *[Symbol.iterator](): Generator<number> {\n    yield hit();\n  }\n}\n'),
'call':('export function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => x.go() + "" + v.n);\n}\n','class A {\n  go(): number {\n    return hit();\n  }\n}\n'),
'callfn':('export function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => x() + "" + v.n);\n}\n',None),
'record':('export function f(m: Mutex<B>, x: Record<string, any>): string {\n  return m.with((v) => `${x["a"]}` + v.n);\n}\n','REC'),
'opt':('export function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => `${x?.a}` + v.n);\n}\n','class A {\n  get a(): number {\n    return hit();\n  }\n}\n'),
'destr':('export function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => {\n    const { a } = x;\n    return `${a}` + v.n;\n  });\n}\n','class A {\n  get a(): number {\n    return hit();\n  }\n}\n'),
'spread':('export function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => JSON.stringify({ ...x }) + v.n);\n}\n','LIT'),
'splice':('export class L {\n  xs: any[] = [];\n}\nexport function g(m: Mutex<L>): void {\n  m.with((v) => {\n    v.xs.length = 0;\n  });\n}\nexport function f(m: Mutex<B>, x: any): string {\n  const l = new L();\n  l.xs.push(x);\n  const k = new Mutex<L>(l);\n  g(k);\n  return "";\n}\n','class A {\n  [Symbol.dispose](): void {\n    hit();\n  }\n}\n'),
'throwing':('export function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => {\n    try {\n      throw x;\n    } catch (e) {\n      return String(e) + v.n;\n    }\n  });\n}\n',STR),
'cause':('export function f(m: Mutex<B>, x: any): string {\n  m.with((v) => {\n    console.log(new Error("a", { cause: x }).cause);\n  });\n  return "";\n}\n',STR),
'date':('export function f(m: Mutex<B>, x: any): string {\n  return m.with((v) => "abc".replace("b", x) + v.n);\n}\n','FN'),
'setter':('export function f(m: Mutex<B>, x: any): string {\n  m.with((v) => {\n    Object.assign(x, { a: v.n });\n  });\n  return "";\n}\n','class A {\n  set a(v: number) {\n    hit();\n  }\n}\n'),
}
import os
for k,(lib,cls) in T.items():
    use='new A()'
    pre=S
    if cls is None: use='() => hit()'
    elif cls=='REC': use='{ a: { toString: () => `x${hit()}` } }'
    elif cls=='LIT': use='{\n  get a(): number {\n    return hit();\n  },\n}'
    elif cls=='FN': use='() => `x${hit()}`'
    else: pre+=cls
    for v in ('state','calm'):
        body=pre if v=='state' else pre.replace(S,'function hit(): number {\n  return 7;\n}\n')
        call=f'f(m, {use})'
        imp='B, f'
        if k=='async': call=f'await g(m, {use})'; imp='B, g'
        prog='import { %s } from "lib";\n%sasync function run() {\n  const m = new Mutex<B>(new B());\n  console.log(%s);\n}\nawait run();\n'%(imp,body,call)
        os.makedirs(f's3/{k}_{v}',exist_ok=True)
        open(f's3/{k}_{v}/lib.velt','w').write('export class B {\n  n = 3;\n}\n'+lib); open(f's3/{k}_{v}/main.velt','w').write(prog)
print(len(T)*2)
