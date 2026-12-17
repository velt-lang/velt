// Node twin of mapped_record_view.velt (types erased).
function signal(target) {
  const s = target;
  s.$set = (v) => {
    console.log("set", v.title);
  };
  return s;
}

function accessor(p) {
  return p;
}

const props = { title: "hello", n: 2 };
const p = accessor(signal(props));
const k1 = "title";
const k2 = 3;
console.log(p.title, p["n"], k1, k2);
p.$set({ title: "x" });
console.log(typeof p.$set, Object.keys(p).length);
