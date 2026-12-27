interface Op { run(n: number): number }
interface OpF { run: (n: number) => number }
class M implements Op { k = 2; run(n: number): number { return n * this.k } }
class F { run: (n: number) => number; constructor(k: number) { this.run = (n) => n + k } }
function a(o: Op): number { return o.run(5) }
function b(o: OpF): number { const f = o.run; return f === o.run ? o.run(5) : -1 }
console.log(a(new M()))
const lit: OpF = { run: (n) => n - 1 }
const lit2: OpF = { run(n: number) { return n * 10 } }
console.log(b(lit), b(lit2))
const back: OpF = lit
console.log(b(back))
