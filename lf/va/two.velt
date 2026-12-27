interface R { read(): string }
interface W { write(s: string): void; count: number }
class F implements R, W { b = ""; count = 0; read(): string { return this.b } write(s: string): void { this.b += s; this.count++ } }
class U { b = ""; count = 0; read(): string { return "u" + this.b } write(s: string): void { this.b += s; this.count += 2 } }
for (const a of [new F(), new U()] as any[]) { const r = a as R, w = a as W; w.write("x"); w.count += 10; console.log(r.read(), a.count, (r as any) === (w as any)); const w2 = (r as any) as W; w2.count = 1; console.log(w.count) }
