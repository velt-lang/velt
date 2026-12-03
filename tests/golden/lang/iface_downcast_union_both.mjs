// Node twin of iface_downcast_union_both.velt: the same program with its types removed.
function areaOf(s) {
  return s.area();
}

const both = { area: () => 2, name: () => "b", sides: 3 };
const b = both;
const u = b;
console.log(u === undefined ? "none" : "converted", areaOf(b));
console.log(b.name(), b.sides);
const m = b;
console.log(m?.sides);
const n = b;
console.log(n?.name());
console.log(u.sides, u.name());
function sidesOf(v) {
  return v.sides;
}
console.log(sidesOf(u));
const us = [b].map((e) => e);
console.log(us[0].sides, us[0].name());

class Chapter {
  title() {
    return "one";
  }
  count() {
    return 12;
  }
}

function countOf(v) {
  return v.count();
}
const counted = { count: () => 5 };
console.log(countOf(new Chapter()), countOf(counted));
