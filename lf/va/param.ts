type Small = { a: number }
type Big = { a: number; b: string }
const big: Big = { a: 1, b: "b" }; const an: any = big;
function f(x: Small): void { x.a++ }
f(an); f(an as Small); const s: Small = an; s.a *= 10; console.log(big.a, an.a);
const l: Small[] = []; l.push(an); l[0].a = 5; console.log(big.a);
const m = new Map<string, Small>(); m.set("k", an); const g = m.get("k"); if (g) g.a = 6; console.log(big.a);
function ret(): Small { return an } ret().a = 8; console.log(big.a, JSON.stringify(big))
