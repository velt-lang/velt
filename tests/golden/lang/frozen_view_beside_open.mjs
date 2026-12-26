// Node twin of frozen_view_beside_open.velt.
// check: no leaks
// A write through a view of a frozen object, to a field the program also writes through views of
// objects that are not frozen: refused with the `TypeError` Node throws.

const a = Object.freeze({ name: "a", n: 1 });
const open = { name: "o", n: 2 };
const ha = a, ho = open;
function put(x) { x.name = "w"; }
function inc(x) { x.n++; }
put({ name: "q" }); inc({ n: 0 });
const vo = ho, no = ho;
put(vo); inc(no); console.log(open);
const va = ha;
console.log(va.name);
try { va.name = "z"; console.log("written"); } catch(e) { console.log((e).message); }
console.log(a);
