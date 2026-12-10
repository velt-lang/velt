// Node twin of any_literal_this_iface_value.velt.
function show(c) {
  const a = c;
  console.log(a.twice(), a.twice.call(a));
  const k = "twice";
  console.log(a[k].call(a));
  for (const key in a) {
    console.log(key, typeof a[key]);
  }
}

show({ n: 9, twice() { return this.n * 2; } });
