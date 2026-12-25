// The twin of compress_brotli_long_steps.velt, with Node's zlib.
import zlib from "node:zlib";

const LONG_STEPS =
  "6210e04a5511555521b1a87964f5ecfd5355445555842c6a1e593d7b0000000000ffff1357aa8aa8aa0a8945" +
  "cd23ab67ef9faa22aaaa226451f3c8ead90300000000f80f00000000a0aa88aaaa0000000000000000000000" +
  "00000000000000000000000000000000000000000000000000000000000000000000000000008945cd23ab67" +
  "0f00000000e0bf482a89aa22aaaa02004000000000002016358fac9e3d0000000000000000f8e77cdff7edf3" +
  "78ef3deb73376ff636df7d77db7daf7b4f49df7df3a9bdcf6b7bdff7b5edf5da6bf7ffffffbf37affefffeff" +
  "ff7f5d6effffbfce28f8f4f6de7bfab6eeddbdbe2befbbcd3e";
const LONG_LAST_STEP =
  "0202e0cafadffff3ffffffff46caa5b63ee6dae7bec7fadffff3ffffffff46caa5b63ee6dae73e000078c395" +
  "f5bfffe7ffffffff8d944b6d7dccb5cf7d8ff5bfffe7ffffffff8d944b6d7dccb5cf7d0000f00000000000ac" +
  "fffd3fffffffff6fa45c6aeb63ae7dee03000000000000000000000000000000000000008017acb0fef7fffc" +
  "ffffffbf9172a9ad8fb9f6b90f000000000000007800ffefbfffffff1f0000e0ffffffffff030000fcff0100" +
  "00";

async function inTwo(input, cut) {
  const d = zlib.createBrotliDecompress();
  const parts = [];
  d.on("data", (chunk) => parts.push(chunk));
  const end = new Promise((resolve, reject) => d.on("end", resolve).on("error", reject));
  d.write(input.subarray(0, cut));
  d.end(input.subarray(cut));
  await end;
  return Buffer.concat(parts).toString("hex");
}

const input = Buffer.from(LONG_STEPS, "hex");
const want = zlib.brotliDecompressSync(input).toString("hex");
console.log(input.length, want);
let same = 0;
for (let cut = 1; cut < input.length; cut++) {
  if ((await inTwo(input, cut)) === want) same++;
  else console.log("cut at", cut, "other bytes");
}
console.log("cuts that decode the same:", same);

const last = Buffer.from(LONG_LAST_STEP, "hex");
console.log(last.length, zlib.brotliDecompressSync(last).length);
let refused = 0;
for (let cut = 1; cut < last.length; cut++) {
  try {
    const out = zlib.brotliDecompressSync(last.subarray(0, cut));
    console.log("truncated at", cut, "but decoded to", out.length, "bytes");
  } catch {
    refused++;
  }
}
console.log("truncated streams refused:", refused);
