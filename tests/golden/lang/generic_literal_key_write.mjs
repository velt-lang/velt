// Node twin of generic_literal_key_write.velt.
function grow(s, k, by) {
  s[k] += by;
}

function reset(s, k) {
  s[k] = 0;
  return (s[k] = 10);
}

class Box {
  count = 1;
}

const o = { count: 1, name: "o" };
grow(o, "count", 5);
console.log(o.count);
const b = new Box();
grow(b, "count", 2);
console.log(b.count, reset(b, "count"), b.count);
