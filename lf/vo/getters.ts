interface HasSize { readonly size: number; tag(): string }
interface Rw { size: number; tag(): string }
class G implements HasSize { tag(): string { return "g" } private n = 3; get size(): number { return this.n * 2 } grow(): void { this.n++ } }
class GS implements HasSize, Rw { tag(): string { return "gs" } private n = 1; get size(): number { return this.n } set size(v: number) { this.n = v * 10 } }
class P implements HasSize, Rw { tag(): string { return "p" } size = 7 }
function r(h: HasSize): number { return h.size }
function w(h: Rw): number { h.size = 4; return h.size }
const g = new G(); g.grow()
console.log(r(g), r(new GS()), r(new P()))
console.log(w(new GS()), w(new P()), w({ size: 1, tag: () => "l" }))
const hs: HasSize[] = [g, new GS(), new P(), { size: 9, tag: () => "m" }]
console.log(hs.map((h) => h.size + h.tag()).join())
