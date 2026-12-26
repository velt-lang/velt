class A { static make() { return 1; } }
class P { x = 1; }
const reg: any = { A, P };
for (const k of ["A", "P"]) console.log(k, reg[k].hasOwnProperty("make"));
