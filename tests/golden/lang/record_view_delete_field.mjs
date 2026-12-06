// Node twin of tests/golden/lang/record_view_delete_field.velt: the instance sealed.
class P {
  name = "pen";
  n = 1;
}
const y = Object.seal(new P());
const ry = y;
delete ry.missing;
console.log(Object.keys(ry).join(","));
delete ry.name;
console.log("not reached");
