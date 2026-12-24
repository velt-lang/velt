// check: no leaks
// `===` between a union of classes and a class they all extend (#6016): the object itself.
class Base {
    b = 1;
}
class Sub extends Base {
    s = 2;
}
class Other extends Base {
    o = 7;
}
const x = new Sub();
const y = new Other();
const u = x;
console.log(u === x, x === u, u !== y, u == x, u != y);
function same(a, b) {
    return a === b;
}
function sameOptions(a, b) {
    return b === a;
}
console.log(same(u, x), same(undefined, x), sameOptions(u, x), sameOptions(null, undefined));
const all = [x, y];
console.log(all.map((e) => e === u), all.filter((e) => e !== u).length);
export {};
