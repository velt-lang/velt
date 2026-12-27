interface S { area(): number; name?(): string }
class Sq implements S { constructor(public s: number) {} area(): number { return this.s * this.s } }
class Ci { constructor(public r: number) {} area(): number { return this.r * 3 } name(): string { return "ci" + this.r } }
const l: any[] = [new Sq(2), new Ci(3), { area: () => 7 }, { area() { return 8 }, name: () => "lit" }];
for (const a of l) { const s = a as S; console.log(s.area(), s.name ? s.name() : "none", s === a) }
