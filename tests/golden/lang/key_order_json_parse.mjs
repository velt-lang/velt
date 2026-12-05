function make() {
  return { name: "n", id: 1 };
}

function makeOpt() {
  return { b: 1, a: 2 };
}

const it = make();
console.log(JSON.stringify(it), Object.keys(it).join(","));
const back = JSON.parse(`{"name":"m","id":2}`);
console.log(JSON.stringify(back), Object.keys(back).join(","));
const o = makeOpt();
console.log(JSON.stringify(o), Object.keys(o).join(","));
const parsed = JSON.parse(`{"b":3,"a":4,"note":"x"}`);
console.log(JSON.stringify(parsed), Object.keys(parsed).join(","));
