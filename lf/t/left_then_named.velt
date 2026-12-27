interface Slim { a: number }
interface More { a: number; b?: string }
const wide = { a: 1, b: "own", c: true };
const copy: Slim = { ...wide };
const m = copy as More;
m.b = "two";
console.log(m.b, JSON.stringify(copy), Object.keys(copy).join());
