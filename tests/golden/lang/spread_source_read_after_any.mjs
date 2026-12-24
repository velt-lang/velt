// `{ ...o, a, b }` whose own keys replace every field of `o` still lists its keys in `o`'s
// order: `o` is used there, so an earlier use that could take it over(an `any` parameter, an
// array) only shares it.

function look(x) {
  return x === null;
}
function generic(a , b , o) {
  look(o);
  return { ...o, a, b };
}
function plain(a , b , o) {
  look(o);
  return { ...o, a, b };
}
function parsed(text) {
  const o = JSON.parse(text);
  look(o);
  return { ...o, a: 1, b: 2 };
}
function kept(o) {
  const hold = [o];
  hold.length = 0;
  return { ...o, a: 1, b: 2 };
}
function branches(o , f) {
  if(f) {
    look(o);
  }
  const hold = [o];
  const r = { ...o, a: 1, b: hold.length };
  hold.pop();
  return { ...o, ...r, b: 0 };
}
console.log(generic(1, "b", { b: "x" }), generic(1, 2, { a: 3 }));
console.log(plain(1, 2, { b: 3 }), plain(1, 2, { a: 3 }), plain(1, 2, {}));
console.log(parsed('{"b":1,"a":2}'), parsed('{"a":1,"b":2}'));
console.log(kept({ b: 1 }), branches({ b: 1 }, true), branches({ a: 1 }, false));
