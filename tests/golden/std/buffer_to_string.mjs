// The Node twin of tests/golden/std/buffer_to_string.velt.
function show(s) {
  return `${s.length} ${JSON.stringify(s)}`;
}

const b = Buffer.from([0x41, 0xe9, 0xff, 0x80, 0x3d, 0xd8, 0x00, 0xdc, 0x00, 0xd8, 0x7a]);
console.log(show(b.toString()));
for (const e of ["utf8", "utf-8", "UTF-8", "ascii", "latin1", "binary", "hex", "Hex", "base64", "base64url", "utf16le", "ucs2", "UCS-2", "utf-16le"]) {
  console.log(e, show(b.toString(e)));
}
console.log(show(b.toString("utf16le", 1)));
console.log(show(b.toString("hex", 2, 5)));
console.log(show(b.toString("hex", -3, 100)));
console.log(show(b.toString("hex", 5, 2)));
console.log(show(b.toString("hex", 1.7, 3.2)));
console.log(show(b.toString("hex", NaN, NaN)));
console.log(show(b.toString("hex", NaN)));
console.log(show(b.toString(undefined, 0, 1)));
console.log(show(b.toString("nope", 11)));
console.log(show(b.toString("nope", 3, 3)));
for (const e of ["nope", ""]) {
  try {
    b.toString(e);
  } catch (err) {
    console.log(err.name, JSON.stringify(err.message));
  }
}
const text = Buffer.from("héllo wörld, a longer line of text past twenty-three bytes €");
console.log(show(text.toString()));
console.log(show(text.toString("latin1", 0, 12)));
console.log(show(text.toString("ascii", 0, 12)));
console.log(show(Buffer.from("plain ascii text that is longer than the inline size").toString("latin1")));
console.log(show(Buffer.from("ASCII low bits").toString("ascii")));
console.log(show(Buffer.from("Hi €", "utf16le").toString("utf16le")));
console.log(show(Buffer.from("aGVsbG8gd29ybGQ=", "base64").toString()));
console.log(show(Buffer.alloc(0).toString("hex")));
