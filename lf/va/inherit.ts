class Base { id = 1; who(): string { return "base" + this.id } }
class Mid extends Base { mid = 2; override who(): string { return "mid" + this.id } }
class Low extends Mid { low = 3 }
interface W { id: number; who(): string }
interface L { low: number; mid: number; who?(): string }
for (const a of [new Base(), new Mid(), new Low()] as any[]) { const w = a as W; w.id = 5; console.log(w.who(), a.id, a.who()) }
const x: any = new Low(); const l = x as L; l.low += l.mid; console.log(x.low, l.who ? l.who() : "-")
