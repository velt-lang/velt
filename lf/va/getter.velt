interface H { size: number }
interface R { readonly size: number }
class G { n = 3; get size(): number { return this.n * 2 } }
class GS { n = 1; get size(): number { return this.n } set size(v: number) { this.n = v * 10 } }
class P { size = 7 }
class D extends GS { extra = 1 }
const l: any[] = [new G(), new GS(), new P(), new D(), { size: 9 }, { get size() { return 11 } }];
for (const a of l) { const r = a as R; console.log(r.size, r === a) }
for (const a of [l[1], l[2], l[3], l[4]]) { const h = a as H; h.size = 4; console.log(h.size, a.size) }
