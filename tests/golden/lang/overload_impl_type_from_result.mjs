class Cell {
  value = undefined;
  state = "idle";
  set(v) {
    this.value = v;
    this.state = "ready";
    return this;
  }
}

function read(keyOrSource, fetch) {
  const cell = new Cell();
  if (typeof keyOrSource === "string") {
    return fetch ? cell.set(fetch(keyOrSource)) : cell;
  }
  return cell;
}

const a = read(() => 42);
console.log(a.state, a.value === undefined);
const b = read("user", (k) => k.length);
console.log(b.state, b.value + 1);
const c = read(() => "s");
console.log(c.state);
