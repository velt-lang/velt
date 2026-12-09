// Node twin of any_call_enum_params.velt.
const Dir = { Up: "up", Down: "down" };
const Color = { Red: 1, Green: 5 };

function show(d, c) {
  return `${d} ${c} ${d === Dir.Down} ${c === Color.Green}`;
}

const f = show;
console.log(f("up", 5));
console.log(f(Dir.Down, Color.Red));
const pick = (d) => (d === null ? "none" : d);
console.log(pick("down"), pick(null));
