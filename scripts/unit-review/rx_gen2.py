C='''class P {
  constructor(public n: number) {}
  get twice(): number {
    return this.n * 2;
  }
  go(): string {
    return "go" + this.n;
  }
}
'''
P={
's_get':C+'const a: unknown = new P(3);\nconst o = a as object;\nconsole.log(Reflect.get(o, "twice"), Reflect.get(o, "n"), Reflect.has(o, "go"), Reflect.ownKeys(o));\n',
's_get2':C+'function read(o: object, k: string): unknown {\n  return Reflect.get(o, k);\n}\nconst list: object[] = [new P(1), new P(2)];\nconsole.log(list.map((o) => read(o, "twice")), typeof read(list[0], "go"));\n',
's_prim':'class M {\n  constructor(private c: number) {}\n  valueOf(): number {\n    return this.c;\n  }\n  toString(): string {\n    return "M" + this.c;\n  }\n}\nconst xs: unknown[] = [new M(3), new M(4)];\nconsole.log(Number(xs[0]), String(xs[1]), `${xs[0]}`, xs.join("+"), xs.includes(3));\n',
's_prim2':'class M {\n  [Symbol.toPrimitive](h: string): string | number {\n    return h === "number" ? 5 : "p" + h;\n  }\n}\nconst x: unknown = new M();\nconsole.log(Number(x), String(x), `${x}`);\nconst a: any = x;\nconsole.log(a + 1, a * 2, a == "pdefault");\n',
's_json':'class J {\n  a = 1;\n  toJSON(k: string): unknown {\n    return { k, a: this.a };\n  }\n}\nconst x: unknown = { p: new J(), q: [new J()] };\nconsole.log(JSON.stringify(x));\n',
's_err':'class E2 extends Error {\n  constructor(m: string, readonly extra: number) {\n    super(m);\n  }\n  get info(): string {\n    return "i" + this.extra;\n  }\n}\nfunction f(): void {\n  throw new Error("out", { cause: new E2("in", 4) });\n}\ntry {\n  f();\n} catch (e) {\n  const c = (e as Error).cause;\n  console.log(c instanceof E2, Reflect.get(c as object, "info"), String(c));\n}\n',
's_ent':C+'const a: unknown = { x: new P(1), y: 2 };\nconsole.log(Object.entries(a as object).length, Object.values(a as object), Object.keys(a as object));\nconsole.log(Object.fromEntries(Object.entries(a as object)));\n',
's_iter':'class R {\n  constructor(private n: number) {}\n  *[Symbol.iterator](): Generator<number> {\n    for (let i = 0; i < this.n; i++) {\n      yield i;\n    }\n  }\n}\nfunction sum(x: Iterable<number>): number {\n  let s = 0;\n  for (const v of x) {\n    s += v;\n  }\n  return s;\n}\nconsole.log(sum(new R(4)), Array.from(new R(3)), Math.max(...new R(5)));\nconst m = new Map([["a", new R(2)]]);\nconsole.log([...m.values()].map((r) => [...r]));\n',
's_deep':'import { deepEqual } from "node:assert";\nclass Q {\n  constructor(public n: number) {}\n}\nconst a: unknown = { q: new Q(1) };\nconst b: unknown = { q: new Q(1) };\nlet r = "eq";\ntry {\n  deepEqual(a, b);\n} catch (e) {\n  r = "ne";\n}\nconsole.log(r);\n',
's_late':C+'function hold(x: unknown): unknown[] {\n  return [x];\n}\nfunction* walk(): Generator<unknown> {\n  for (const x of hold(new P(7))) {\n    yield Reflect.get(x as object, "twice");\n  }\n}\nasync function main() {\n  await Promise.resolve();\n  for (const v of walk()) {\n    console.log(v);\n  }\n  const got: unknown = await Promise.resolve(hold(new P(8))[0]);\n  console.log(Reflect.get(got as object, "twice"), /a/.exec("ba")?.index);\n}\nawait main();\n',
's_apply':C+'const p: unknown = new P(5);\nconst go = Reflect.get(p as object, "go") as (...a: unknown[]) => unknown;\nconsole.log(Reflect.apply(go, p, []));\nconsole.log(Reflect.getPrototypeOf(p as object) === P.prototype);\n',
's_recfn':C+'const r: Record<string, () => string> = {};\nconst p = new P(1);\nr.a = () => p.go();\nr.b = p.go.bind(p);\nconsole.log(Object.keys(r).map((k) => r[k]()));\nconst w = r as Record<string, unknown>;\nconsole.log(typeof w.a, (w.b as () => string)());\n',
's_sets':'const r: Record<string, RegExp> = { d: /\\d/g };\nfor (const [k, re] of Object.entries(r)) {\n  re.lastIndex = 1;\n  console.log(k, re.test("12"), re.lastIndex);\n}\nconst t = { re: /a/y };\nconst { re } = t;\nre.lastIndex = "ab".length;\nconsole.log(re.exec("bba")?.index, t);\nlet i = 3;\nre.lastIndex = i--;\nconsole.log(re.lastIndex, i);\nre.lastIndex = Number("4");\nre.lastIndex = +true;\nconsole.log(re.lastIndex);\n',
}
import glob,os
for f in glob.glob('p/*.ts'): os.unlink(f)
for k,v in P.items(): open(f'p/{k}.ts','w').write(v)
