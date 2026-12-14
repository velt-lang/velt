// Node twin of any_held_generic_fn_shapes.velt.
class Box {
  constructor(value) {
    this.value = value;
  }
  get() {
    return this.value;
  }
  wrap() {
    return new Box({ value: this.value });
  }
}
function hold(x) {
  return new Box(x);
}
const held = hold(1);
const pair = [1, 2];
const [first] = pair;
console.log(first, held.value);
console.log(held.get());
