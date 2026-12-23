// The Node twin of tests/golden/std/fs_write_bytes.velt. Velt's `u8[]` is a `Buffer` here,
// `readFileBytesSync` is `readFileSync` and `removeSync` is `rmSync`. Node leaves open what
// `writeFile` writes when its bytes change before it is done; Velt copies them at the call,
// so the twin passes a copy.
import { appendFileSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { appendFile, writeFile } from "node:fs/promises";

const readFileBytesSync = (path) => readFileSync(path);
const text = (e) => {
  const message = e.message.split(`${process.cwd()}\\`).join("").split("\\").join("/");
  return e.code === undefined ? message : `${e.code} ${message}`;
};
const show = (what, path) => console.log(`${what}: [${[...readFileSync(path)].join(" ")}]`);
const same = (what, path, bytes) => {
  const back = readFileSync(path);
  console.log(what, back.length, back.equals(bytes));
};
const failure = (f) => {
  try {
    f();
    return "no error";
  } catch (e) {
    return text(e);
  }
};
const attempt = (what, f) => console.log(`${what}: ${failure(f)}`);
const alike = (what, f) => {
  const bytes = failure(() => f(true));
  console.log(what, bytes.slice(0, 6), bytes === failure(() => f(false)));
};

const dir = "velt_fs_write_bytes_tmp";
rmSync(dir, { recursive: true, force: true });
mkdirSync(dir);
const a = `${dir}/a.bin`;
{
  // Each of the four, over a longer file and over one that is not there.
  writeFileSync(a, "a longer first text");
  writeFileSync(a, Buffer.from([0, 255, 128, 10, 13, 65]));
  show("writeFileSync", a);
  appendFileSync(a, Buffer.from([1, 2]));
  show("appendFileSync", a);
  appendFileSync(`${dir}/made.bin`, Buffer.from([7, 0, 8]));
  show("appendFileSync makes", `${dir}/made.bin`);
  await writeFile(a, Buffer.from([200, 201]));
  show("writeFile", a);
  await appendFile(a, Buffer.from([202]));
  show("appendFile", a);
  await appendFile(`${dir}/made2.bin`, Buffer.from([9]));
  show("appendFile makes", `${dir}/made2.bin`);

  // Text and bytes in one file; no bytes at all.
  appendFileSync(a, "é");
  await appendFile(a, "!");
  show("text after bytes", a);
  appendFileSync(a, Buffer.from([]));
  await appendFile(a, Buffer.from([]));
  show("nothing appended", a);
  writeFileSync(a, Buffer.from([]));
  show("writeFileSync of nothing", a);
  await writeFile(`${dir}/empty.bin`, Buffer.from([]));
  show("writeFile of nothing", `${dir}/empty.bin`);

  // Over a megabyte.
  const big = Buffer.alloc(3000017);
  for (let i = 0; i < 3000017; i++) {
    big[i] = (i * 7 + (i >> 8)) & 255;
  }
  writeFileSync(a, big);
  same("big writeFileSync", a, big);
  await writeFile(`${dir}/big.bin`, big);
  same("big writeFile", `${dir}/big.bin`, big);
  await appendFile(`${dir}/big.bin`, big);
  console.log("big appendFile", readFileBytesSync(`${dir}/big.bin`).length);

  // Views: the bytes they view, no more.
  const eight = new Uint8Array([10, 11, 12, 13, 14, 15, 16, 17]);
  writeFileSync(a, eight);
  show("Uint8Array", a);
  writeFileSync(a, eight.subarray(2, 5));
  appendFileSync(a, new DataView(eight.buffer, 6, 2));
  show("a part and a DataView", a);
  await writeFile(a, eight.subarray(5));
  await appendFile(a, new Uint16Array(eight.buffer, 2, 2));
  show("a part and a Uint16Array", a);
  await writeFile(a, eight.subarray(3, 3));
  show("an empty part", a);

  // Changed right after the call: what was passed is written.
  const mine = [1, 2, 3];
  const writing = writeFile(a, Buffer.from(mine));
  mine[0] = 99;
  mine.push(4);
  await writing;
  show("changed after the call", a);

  // The errors are the text form's.
  attempt("into missing", () => {
    writeFileSync(`${dir}/no/such.bin`, Buffer.from([1]));
  });
  attempt("append into missing", () => {
    appendFileSync(`${dir}/no/such.bin`, Buffer.from([1]));
  });
  attempt("a 0 in the path", () => {
    writeFileSync("a\0b", Buffer.from([1]));
  });
  alike("to a directory", (bytes) => {
    bytes ? writeFileSync(dir, Buffer.from([1])) : writeFileSync(dir, "x");
  });
  alike("append to a directory", (bytes) => {
    bytes ? appendFileSync(dir, Buffer.from([1])) : appendFileSync(dir, "x");
  });
  try {
    await writeFile(`${dir}/no/such.bin`, Buffer.from([1]));
  } catch (e) {
    console.log("async into missing", text(e));
  }
  try {
    await appendFile(dir, Buffer.from([1]));
  } catch (e) {
    console.log("async append to a directory", e.code);
  }

  rmSync(dir, { recursive: true });
}
