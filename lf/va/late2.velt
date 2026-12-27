type T = { n: number; m?: string }
type T2 = { m: string }
function mk(): any { return { n: 1 } }
const a = mk(); const t = a as T; t.m = "m"; const t2 = a as T2; t2.m += "2";
console.log(a.m, t.m, Object.keys(a).join());
const b = mk(); b.m = "dyn"; const t3 = b as T2; t3.m += "!"; console.log(b.m, (b as T).m)
