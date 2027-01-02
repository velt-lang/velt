// node bench/any_keys/forms.mjs <dir>: one small program per way of giving an empty object held as `any` a key,
// and per way of looking at it afterwards.
import { writeFileSync, mkdirSync } from "node:fs";

const dir = process.argv[2];
mkdirSync(dir, { recursive: true });
const K = `const k = "a".slice(process.argv.length * 0);`;
const show = `console.log(o.a, JSON.stringify(o), Object.keys(o).join());`;

const forms = {
  reflect_set: `const o: any = {};\n${K}\nReflect.set(o, k, 1);\n${show}`,
  object_assign: `const o: any = {};\nObject.assign(o, { a: 1 });\n${show}`,
  object_assign_any: `const o: any = {};\nconst src: any = { a: 1, b: "x" };\nObject.assign(o, src);\n${show}`,
  define_property: `const o: any = {};\n${K}\nObject.defineProperty(o, k, { value: 1, enumerable: true, writable: true, configurable: true });\n${show}`,
  nullish_assign: `const o: any = {};\n${K}\no[k] ??= 1;\no[k] ??= 2;\n${show}`,
  or_assign: `const o: any = {};\n${K}\no[k] ||= 1;\n${show}`,
  add_assign: `const o: any = {};\n${K}\no[k] = 1;\no[k] += 2;\no[k] *= 3;\n${show}`,
  as_value: `const o: any = {};\n${K}\nconst v = (o[k] = 1);\nconsole.log(v);\n${show}`,
  destructure_array: `const o: any = {};\n${K}\n[o[k]] = [1];\n${show}`,
  destructure_object: `const o: any = {};\n${K}\n({ x: o[k] } = { x: 1 });\n${show}`,
  for_of_target: `const o: any = {};\n${K}\nfor (o[k] of [1, 2]) {}\n${show}`,
  let_typed: `const e = {};\nlet o: any = e;\n${K}\no[k] = 1;\n${show}`,
  let_typed_named: `const e = {};\nlet o: any = e;\no.a = 1;\n${show}`,
  param_typed: `function fill(t: any): void {\n  t.a = 1;\n}\nconst e = {};\nfill(e);\nconst o: any = e;\n${show}`,
  spread_after: `let o: any = {};\n${K}\no[k] = 1;\nconst c = { ...o };\nconsole.log(JSON.stringify(c));\n${show}`,
  entries_after: `let o: any = {};\n${K}\no[k] = 1;\no.b = "x";\nconsole.log(JSON.stringify(Object.entries(o)), JSON.stringify(Object.values(o)));\n${show}`,
  record_after: `let o: any = {};\n${K}\no[k] = 1;\nconst r = o as Record<string, number>;\nr.b = 2;\nconsole.log(r.a, r[k], Object.keys(r).join());\n${show}`,
  typed_after: `let o: any = {};\n${K}\no[k] = 1;\nconst t = o as { a: number };\nconsole.log(t.a);\nt.a = 5;\n${show}`,
  equal_after: `let o: any = {};\nconst same = o;\n${K}\no[k] = 1;\nconsole.log(same === o, same.a);\n${show}`,
  clone_after: `let o: any = {};\n${K}\no[k] = [1];\nconst c = structuredClone(o);\nconsole.log(JSON.stringify(c));\n${show}`,
  has_own: `let o: any = {};\n${K}\no[k] = 1;\nconsole.log(Object.hasOwn(o, "a"), o.hasOwnProperty(k), "a" in o, "b" in o);\n${show}`,
  delete_after: `let o: any = {};\n${K}\no[k] = 1;\no.b = 2;\ndelete o[k];\n${show}`,
  getter_name: `let o: any = {};\nfor (const k of ["toString", "constructor", "__proto__x", "length"]) o[k] = 1;\nconsole.log(JSON.stringify(o), Object.keys(o).join());`,
  many_keys: `let o: any = {};\nfor (let i = 0; i < 200; i++) o["k" + i] = i;\nlet sum = 0;\nfor (const k in o) sum += o[k];\nconsole.log(sum, Object.keys(o).length);`,
  loop_new: `let total = 0;\nfor (let i = 0; i < 1000; i++) {\n  const o: any = {};\n  o["k" + (i % 3)] = i;\n  total += Object.keys(o).length;\n}\nconsole.log(total);`,
  in_array_push: `const xs: any[] = [];\nxs.push({});\n${K}\nxs[0][k] = 1;\nconsole.log(JSON.stringify(xs));`,
  in_map: `const m = new Map<string, any>();\nm.set("x", {});\n${K}\nm.get("x")[k] = 1;\nconsole.log(JSON.stringify(m.get("x")));`,
  in_record: `const r: Record<string, any> = {};\nr.x = {};\n${K}\nr.x[k] = 1;\nconsole.log(JSON.stringify(r));`,
  default_param: `function f(o: any = {}): any {\n  o.a = 1;\n  return o;\n}\nconsole.log(JSON.stringify(f()));`,
  arrow_result: `const make = (): any => ({});\nconst o = make();\n${K}\no[k] = 1;\n${show}`,
  json_parse: `const o: any = JSON.parse("{}");\n${K}\no[k] = 1;\n${show}`,
  class_static: `class C {\n  static bag: any = {};\n}\n${K}\nC.bag[k] = 1;\nconsole.log(JSON.stringify(C.bag));`,
  as_any: `const o = {} as any;\n${K}\no[k] = 1;\n${show}`,
  let_as_any: `let o = {} as any;\n${K}\no[k] = 1;\n${show}`,
  object_type: `const o: object = {};\n${K}\n(o as any)[k] = 1;\nconsole.log(JSON.stringify(o));`,
  generic_box: `class Box<T> {\n  constructor(public v: T) {}\n}\nconst b = new Box<any>({});\n${K}\nb.v[k] = 1;\nconsole.log(JSON.stringify(b.v));`,
  promise: `async function get(): Promise<any> {\n  return {};\n}\nget().then((o) => {\n  o.a = 1;\n  console.log(JSON.stringify(o));\n});`,
};

for (const [name, src] of Object.entries(forms)) {
  writeFileSync(`${dir}/${name}.velt`, src + "\n");
}
