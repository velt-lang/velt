// Node twin of any_later_cast_field_written_after.velt: prints its .out.

function run() {
  const o = { q: 1 };
  o.p = 3;
  const m = o;
  o.p = 4;
  console.log(m.p);
}
run();
