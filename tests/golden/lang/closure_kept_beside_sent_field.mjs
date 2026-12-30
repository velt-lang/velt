class Left {
  hits = 0;
  f = () => { this.hits++; };
}

class Other {
  hits = 0;
  constructor() {
    this.f = () => { this.hits++; };
  }
}

class Right {
  f = () => { console.log("right"); };
}

function main() {
  const a = new Left();
  const b = new Other();
  const c = [];
  c.push(new Right().f);
  a.f();
  b.f();
  const job = c.shift();
  job();
  console.log(a.hits, b.hits);
}
main();
