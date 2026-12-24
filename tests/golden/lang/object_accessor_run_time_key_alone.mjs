// Node twin of object_accessor_run_time_key_alone.velt.
function add(from, k) {
  let made = {};
  for (const x of [k, k + k]) {
    made = {
      ...made,
      get [x]() {
        return from[x];
      },
      set [x](v) {
        from[x] = v;
      }
    };
  }
  return made;
}
const source = { a: 1, aa: [1, 2] };
const o = add(source, "a");
console.log(o.a, Object.keys(o).join(), "aa" in o);
o.aa = 5;
console.log(source.aa, { ...o });
const name = "top";
function named(name2) {
  return {
    get [name2]() {
      return "inner " + name2;
    }
  };
}
const inner = named("given");
console.log(inner.given, inner[name], { [name]: 1 });
