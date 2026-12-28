const b = Buffer.from("hi");
console.log(b.toString(), b.toString("hex"), b["toString"]("base64"));
const list = [b, Buffer.from("ok")];
console.log(String(b), `${b}`, b + "", list.join(":"), b.join("-"));
const cycle = [];
cycle.push([b, cycle, Buffer.from("ok")], b);
console.log(cycle.join(":"), String(cycle));
cycle.pop();
cycle.pop();
const buf = Buffer.from([251, 254, 65, 66, 67]);
for (const enc of [
  "hex", "HEX", "base64", "base64url", "latin1", "binary", "ascii", "utf8", "UTF-8",
  "utf16le", "UTF-16LE", "ucs2", "ucs-2",
]) {
  console.log(enc, buf.toString(enc));
}
console.log(buf.toString("hex", 1), buf.toString("hex", 1.5, 3.8));
console.log(buf.toString("hex", -2, 20), buf.toString(undefined, 2, 4));
console.log(buf.toString("nope", 4, 1) === "");
try {
  console.log(b.toString("nope"));
} catch (e) {
  const err = e;
  console.log(err.name, err.message);
}
const u = new Uint8Array([104, 105]);
const a = [104, 105];
console.log(u.toString(), u.toString("hex"), u.toString("nope"), a.toString(), a.toString("hex"));
const copy = Buffer.alloc(2);
console.log(copy.write("hi"), copy.equals(b), copy.equals(u));
console.log(copy.write("o", 1), copy.toString(), copy.equals(b));
console.log(copy.equals(Buffer.from("ho")), copy.equals(Buffer.from("hot")));
const view = new Uint8Array([0, 104, 105, 6]);
console.log(b.equals(view.subarray(1, 3)));
try {
  b.equals([104, 105]);
} catch (e) {
  console.log(e.name);
}
const short = Buffer.alloc(3);
console.log(short.write("Åå"), short.toString("hex"));
try {
  short.write("a", -1);
} catch (e) {
  console.log(e.message);
}
