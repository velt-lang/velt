const tracked = new Proxy({ name: "proxy", price: 1 }, {});

class Product {
  name = "pen";
  price = 2;
  stock = 10;
}

const item = new Product();
const { name, ...rest } = item;
const copy = { ...item };
copy.price = 5;
console.log(copy, rest, name, item.price, tracked.price);
console.log(JSON.stringify(item));
