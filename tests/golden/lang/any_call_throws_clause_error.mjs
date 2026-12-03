// Node twin of any_call_throws_clause_error.velt: the same program with its types removed.
class MyErr extends Error {}

const boom = () => {
  throw new MyErr("boom");
};
const fine = () => 7;

function strict(f) {
  return f();
}

function wide(f) {
  return f();
}

function inside(f) {
  try {
    return f();
  } catch (e) {
    throw new MyErr(`${e}`);
  }
}

console.log(strict(fine), wide(fine), inside(fine));
function report(e) {
  console.log("caught", e instanceof MyErr, (e).message);
}

try {
  console.log(strict(boom));
} catch (e) {
  report(e);
}
try {
  console.log(wide(boom));
} catch (e) {
  report(e);
}
try {
  console.log(inside(boom));
} catch (e) {
  report(e);
}
