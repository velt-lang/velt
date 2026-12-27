interface Slim { a: number }
interface More { a: number; b?: string }
const wide = { a: 1, c: true };
const copy: Slim = { ...wide };
function set(m: More): void { m.b = "set"; }
set(copy as More);
console.log(JSON.stringify(copy), JSON.stringify(wide));
