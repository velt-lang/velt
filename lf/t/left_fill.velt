interface Slim { a: number; b?: string }
function pad(o: Slim): Slim { return { ...o, a: o.a + 1 }; }
const wide = { a: 1, b: "x", c: true };
const s: Slim = pad(wide);
console.log(JSON.stringify(s), Object.keys(s).length, "c" in s);
