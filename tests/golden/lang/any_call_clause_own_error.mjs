// Node twin of any_call_clause_own_error.velt: the same program with its types removed.
function check(x) {
  if (x < 0) throw new RangeError("neg " + x);
  return x;
}
const table = { check };

function both(x) {
  if (x > 9) {
    throw new RangeError("big");
  }
  return table.check(x);
}

function viaClause(x) {
  return both(x);
}

for (const x of [1, 10, -1]) {
  try {
    console.log(viaClause(x));
  } catch (e) {
    console.log("caught", (e).name, (e).message);
  }
}
