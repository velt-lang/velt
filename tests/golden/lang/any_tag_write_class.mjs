// The program without its types.

class Item {
  kind = "a";
  n = 1;
}

function turn(item) {
  item.kind = "b";
}

class Lamp {
  st;
  n = 2;
  constructor(st) {
    this.st = st;
  }
  flip() {
    this.st = this.st === "on" ? "off" : "on";
  }
}

class Box {
  level = 1;
  v;
  constructor(v) {
    this.v = v;
  }
  up() {
    this.level = 2;
  }
}

class Task {
  n = 0;
  get phase() {
    return this.n > 0 ? "done" : "new";
  }
}

function name(u) {
  switch (u.kind) {
    case "a":
      return `A${u.n}`;
    case "b":
      return `B${u.n}`;
  }
}

function main() {
  const item = new Item();
  const u = item;
  const kept = new Set([
    u
  ]);
  const list = [
    item
  ];
  console.log(u.kind, name(u));
  turn(item);
  const again = item;
  console.log(u.kind, name(u), JSON.stringify(u));
  console.log(u === again, kept.has(again), [
    u
  ].indexOf(again));
  console.log(list.filter((x)=>x.kind === "b").length);
  const lamp = new Lamp("on");
  const on = lamp;
  lamp.flip();
  console.log(on.st, on.st === "off" ? "dark" : "light");
  lamp.flip();
  console.log(on.st, on.st === "off" ? "dark" : "light");
  const box = new Box("x");
  const level = box;
  box.up();
  console.log(level.level, level.level === 2 ? "two" : "one", level.v);
  const task = new Task();
  const phase = task;
  console.log(phase.phase);
  task.n = 3;
  console.log(phase.phase, phase.phase === "done" ? phase.n : -1);

  const made = {
    wide: false,
    n: 4,
    get door() {
      return this.wide ? "open" : "shut";
    },
  };
  const door = made;
  console.log(door.door);
  made.wide = true;
  console.log(door.door, door.door === "open" ? door.n : -1);
}

main();
