class A { static make() { return 1; } }
class P { x = 1; }
const a: any = A;
const reg: any = { A, P, f: (x: number) => x };
for (const k of Object.keys(reg)) console.log(k, Object.hasOwn(reg[k], "make"));
