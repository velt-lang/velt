// Node twin of any_object_extra_keys_held.velt: its .out is this program's output.

class Im                  {
  hi() {
    return "hi";
  }
  a = 1;
  own = "own";
}

class Deep                  {
  hi() {
    return "hi";
  }
  a = 2;
  in = { a: 5, x: 6 };
  rec = { a: 7, y: 8 };
}

function box   (v) {
  return v;
}

function pass(x) {
  return x;
}

function passN(x) {
  return x;
}

const i = new Im();
console.log(pass(i).own);
const d = new Deep();
console.log(passN(d).in.x);
console.log(pass((d).rec).y);
console.log(pass(box({ a: 1, gen: "g" })).gen);
console.log(pass(box([{ a: 1, el: "e" }])[0]).el);
