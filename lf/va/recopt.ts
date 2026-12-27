type Rec = { [k: string]: string }
type O = { name?: string; id?: string }
const r: Rec = {}; const a: any = r; const o = a as O; o.name = "n"; console.log(r.name, r["name"], JSON.stringify(r));
r.id = "i"; console.log(o.id, o.name); delete r.name; console.log(o.name, a.name)
