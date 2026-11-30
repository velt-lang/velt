// The Node twin of record_view_unknown_of_any.velt.
class Product {
  name = "pen";
  n = 1;
}

const x = new Product();
const r = x;
r.name = "through the record";
console.log(x.name, r.name);
x.n = 4;
console.log(r.n, r === x, r === x);

function view(o) {
  return o;
}
view(x).name = "returned";
console.log(x.name);

const typed = x;
typed.name = "assigned";
x.n = 6;
console.log(x.name, typed.n, Object.keys(typed).join(","), JSON.stringify(typed));

const maybe = x;
if (maybe !== null) {
  maybe.name = "nullable";
}
console.log(x.name);

const u = x;
const fromUnknown = u;
fromUnknown.name = "from unknown";
console.log(x.name, fromUnknown === x);

const ob = new Product();
const fromObject = ob;
fromObject.name = "from object";
console.log(ob.name);

const list = [new Product(), new Product()];
const rows = list;
rows[0].name = "in an array";
console.log(list[0].name, list[1].name);

async function later() {
  const v = await Promise.resolve(x);
  const rv = v;
  rv.n = 9;
  console.log(x.n);
}
later();
