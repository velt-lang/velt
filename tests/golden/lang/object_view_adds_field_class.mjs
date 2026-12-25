// The Node twin of object_view_adds_field_class.velt.
class Box {
  name = "box";
}
function main() {
  const o = { name: "o" };
  const v = o;
  v.extra = 4;
  console.log(v.extra, o.extra, o.name);
  const c = new Box();
  c.extra = 3;
  console.log(c.extra, c.name);
}
main();
