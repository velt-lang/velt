// A value whose type names a class of std beside another member is printed, in a program that
// makes no value of that class (#5939). No class named here may be made in this file, and none
// may be held as `any` or converted to JSON: lang/union_unmade_class_forms.velt does.
const at = { at: "x" };
console.log(at);

const list = ["a"];
console.log(list, list.length);

class Holder {
  h = 1;
}
console.log(new Holder());

const map = new Map ([["k", true]]);
console.log(map);

const pair = [1, "p"];
console.error(pair);
console.log("%o", pair);

function show(x) {
  console.log(x);
}
show({ deep: [{ w: "w" }] });

const shapes = [{ kind: "none" }];
console.log(shapes);
