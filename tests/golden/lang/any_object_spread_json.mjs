// The Node twin of any_object_spread_json.velt.
function show(item) {
  const tagged = { ...item, tag: "x" };
  console.log(JSON.stringify(tagged), tagged);
}

class Lamp {
  name = "lamp";
  price = 1;
  stock = 3;
}

const lamp = new Lamp();
const pen = { name: "pen", price: 2, color: "red" };
show(lamp);
show(pen);
