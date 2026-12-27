interface Slim { a: number }
const wide = { a: 1, c: [1] };
const s: Slim = Object.freeze({ ...wide });
try { (s as { a: number }).a = 5; } catch (e) { console.log((e as Error).name); }
console.log(JSON.stringify(s), Object.isFrozen(s));
