interface Shape { area(): number; name?(): string }
class Sq implements Shape { constructor(public s: number) {} area(): number { return this.s * this.s } }
class Ci implements Shape { constructor(public r: number) {} area(): number { return this.r * 3 } name(): string { return 'ci' + this.r } }
function show(s: Shape): string { return s.area() + ':' + (s.name ? s.name() : 'none') }
const l: Shape[] = [new Sq(2), new Ci(3)]
for (const s of l) console.log(show(s))
class Late implements Shape { area(): number { return 1 } name(): string { return 'late' } }
function mk(): Shape { return new Late() }
console.log(show(mk()))
