// Node twin of any_as_generator_in_written.velt.
// An object held as `any` with a generator that throws in a field, cast to an object type: a write
// through the cast reaches the object, and one to the object is seen through the cast.

function* lines(n) {
  yield "line " + n;
  if (n > 1) {
    throw new RangeError("page " + n);
  }
}

const held = { body: lines(1), n: 1 };
const page = held;
page.n = 5;
console.log(held.n, page === held, page.body === held.body);
held.n = 7;
console.log(page.n);
for (const l of page.body) {
  console.log(l);
}

const shelf = { page: { body: lines(2), n: 2 }, title: "a" };
const book = shelf;
book.page.n = 6;
book.title = "b";
console.log(shelf.page.n, shelf.title);
try {
  for (const l of book.page.body) {
    console.log(l);
  }
} catch (e) {
  console.log(e instanceof RangeError, e.message);
}
