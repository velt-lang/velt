// Node twin of any_call_growing_generic.velt.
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
console.log(held.wrap().value.value);
console.log(held.wrap().wrap().get().value.value);

let deep = new Box("s");
for (let i = 1; i <= 10; i++) {
  deep = deep.wrap();
}
let inner = deep.get();
let levels = 0;
while (typeof inner == "object") {
  inner = inner.value;
  levels++;
}
console.log(levels, inner, JSON.stringify(deep).length);

class Ping {
  constructor(value) {
    this.value = value;
  }
  pong() {
    return new Pong({ value: this.value });
  }
}

class Pong {
  constructor(value) {
    this.value = value;
  }
  ping() {
    return new Ping({ value: this.value });
  }
}

const ball = new Ping(2);
console.log(ball.pong().ping().pong().value.value.value.value);
