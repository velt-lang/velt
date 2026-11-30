// The Node twin of record_view_unknown_of_object.velt.
class Product {
  name = "pen";
  n = 1;
}

const u = new Product();
const fromUnknown = u;
fromUnknown.name = "from unknown";
console.log(u.name, fromUnknown === u);

const ob = new Product();
const fromObject = ob;
fromObject.name = "from object";
ob.n = 2;
console.log(ob.name, fromObject.n);
