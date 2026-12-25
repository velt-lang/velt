// The twin of compress_brotli_distances.velt, with Node's zlib.
import zlib from "node:zlib";

const ONE_SIX =
  "1b9f056864706ca2a24d3c1289a20d2251b48d48138f3488a2ed44e2c522110ae9243e3f8560906bb58712bc" +
  "e0e2e8a6127d7abc3944248848293bf642ce6f83c75fc82ea34221f886643a88dba5171b4ccae1de3ff851dc" +
  "32bb56e9e783f883265233dbaaa820e8aaed1cef1bbaef838040a548a18586a8a514002a620b6de60b3a142a" +
  "ac011fcca9c0524c61e883a0c017108737d0848f583b381084e3478026a2c00d215a142449243a0dfa247ca8" +
  "41f451cbf84249f1a20300bac03fda09618811e62a40b04e0a2be5881d87164713f0c289c8e2cd3bfe038590" +
  "ea9a5010456b4084425adf9e81202fa0466e004211b5e620a8057ad4000aadec803668d0d79a8e8fe1dc1917" +
  "22cb245fcc070c165af6028eec02294e0084dbc688eb2bc4f39fd750fee32320be0452fa42e01335f0141953" +
  "31484a7c51a4f3465326c22f1f0a44b1989d22455309e3aa070c350fb5ada9c68a16d10550f5e697fe278881" +
  "00462925531b2133905a5240acc4bbd5d6d1c6ca2e0238aebbaa4eb22eac841b";
const THREE_FORTY =
  "1b9f05b864706ca2a24d3c1289a20d2251b48d48138f3488a2ed44e2c522110ae9243e3f8560906bb58712bc" +
  "e0e29875d26c2205dff18c673c50080402078542e0a150387c7cfc1772fc3678fc85ec322a14826f48e641dc" +
  "2ebd589b94c3bd7ff0a3b86576add5e783e883267c665bcd05d6d5e21cef1bbaef0320d00a293434c4961c00" +
  "cd6ca1577c416750612d3e985281395318fa2014f89838bca5095faf1d1c0842f123401311b821f2a2204922" +
  "d1a9f5497ca8017dd413be50155eb401d0817fb412c29011e60d20582585ad38626fa1c571025eb84c162fde" +
  "f13f1382774d14c4bc064428a48fdb1310e43135720b84925b5310d4408f6a50682707b4c1a0af351d1f43b9" +
  "33b69065d21773fb60a1658f39b203298e01e12e1871758578fef3daf2bf1d01f91254f485c0276a798a84a9" +
  "182425ba28d279a329cbf8e533208a87ec144e5309e3aaed43cd432d6baab1a2457406552f7ee9ff3f06028c" +
  "1525d3829019482d0ec44adeadb28e3656f60c70bcbaaa4eb22eac841b";

function records(n) {
  const b = Buffer.alloc(n * 12);
  let x = 1;
  for (let i = 0; i < n; i++) {
    x = (x * 1103515245 + 12345) % 2147483648;
    b.writeUInt32LE(i * i, i * 12);
    b.writeUInt32LE((Math.floor(x / 65536) % 7) * 1000, i * 12 + 4);
    b.writeUInt32LE(0x11223344, i * 12 + 8);
  }
  return b;
}

async function byteByByte(input) {
  const d = zlib.createBrotliDecompress();
  const parts = [];
  d.on("data", (chunk) => parts.push(chunk));
  const end = new Promise((resolve, reject) => d.on("end", resolve).on("error", reject));
  for (const byte of input) d.write(Buffer.from([byte]));
  d.end();
  await end;
  return Buffer.concat(parts);
}

const want = records(120);
for (const hex of [ONE_SIX, THREE_FORTY]) {
  const input = Buffer.from(hex, "hex");
  const whole = zlib.brotliDecompressSync(input);
  const fed = await byteByByte(input);
  console.log(whole.length, whole.equals(want), fed.length, fed.equals(want));
}
