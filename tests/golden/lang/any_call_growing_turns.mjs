// Node twin of any_call_growing_turns.velt.
class Ping {
  constructor(value) {
    this.value = value;
  }
  pong() {
    return new Pong([this.value]);
  }
}

class Pong {
  constructor(value) {
    this.value = value;
  }
  ping() {
    return new Ping([this.value]);
  }
}

const ball = new Ping(2);
console.log(JSON.stringify(ball.pong().ping().pong().value));

let rally = new Pong("s");
for (let i = 1; i <= 6; i++) {
  rally = rally.ping().pong();
}
console.log(JSON.stringify(rally.value));
