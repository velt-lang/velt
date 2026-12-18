class Cell {
  value = undefined;
  state = "idle";
}

async function load(src, fetch) {
  const cell = new Cell();
  if (typeof src === "string" && fetch) {
    cell.value = fetch(src);
    cell.state = "ready";
  }
  return cell;
}

async function main() {
  const c = await load(() => 1);
  console.log(c.state, c.value === undefined);
}
main();
