// Node twin of any_held_growing_generic.velt.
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

const held = new Box(1);
const pair = [1, 2];
const [first, second] = pair;
console.log(first, second, held.value);
console.log(held.get());
const box = new Box("a");
console.log(box.wrap().wrap().value.value.value);
