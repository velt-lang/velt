// The other ways a value whose type names a class no code makes is written (#5939): through a
// parameter of the type `any` or `unknown`, spread, as JSON and thrown.

const at = { at: "x" };

const log = (x) => console.log("got", x);
log(at);
const known = at;
console.log(known);
const dynamic = at;
console.log({ ...dynamic }, JSON.stringify(dynamic), JSON.stringify([dynamic]));
console.log(JSON.stringify(at));

const urls = [{ u: null, v: 2 }];
console.log(JSON.stringify(urls));

function fail(x) {
  throw { x };
}
try {
  fail("r");
} catch(e) {
  console.log(e);
}
