interface R { read(): string }
interface W { write(s: string): void; count: number }
interface RW extends R, W { close?(): void }
class F implements R, W { private b = ''; count = 0; read(): string { return this.b } write(s: string): void { this.b += s; this.count++ } }
class C extends F implements RW { closed = false; close(): void { this.closed = true } }
const f = new F(); const r: R = f; const w: W = f; w.write('a'); w.write('b')
console.log(r.read(), w.count, f.count)
const c = new C(); const rw: RW = c; const r2: R = rw; const w2: W = rw
w2.write('z'); if (rw.close) rw.close()
console.log(r2.read(), w2.count, c.closed, 'close' in rw)
w2.count = 40; console.log(c.count, rw.count)
class Only implements W { count = 5; write(s: string): void { this.count += s.length } }
const ws: W[] = [w, w2, new Only()]; for (const x of ws) x.write('qq'); console.log(ws.map((x) => x.count).join())
