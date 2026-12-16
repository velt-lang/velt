class Cell {
  value = undefined;
}

function make(key, init) {
  return init === undefined ? key : new Cell();
}
console.log(make("k"));
