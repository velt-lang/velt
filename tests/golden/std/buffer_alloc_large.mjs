// `Buffer.alloc(n)` from 1 MiB on: all zeros and as long as asked, at 1 MiB exactly, one byte
// more and a size known only when the program runs; written, it reads back.
function zeros(b) {
    let nonzero = 0;
    for (let i = 0; i < b.length; i++) {
        if (b[i] != 0) {
            nonzero++;
        }
    }
    return nonzero;
}

const zero = Math.min(Date.now(), 0);
const sizes = [1048576, 1048577, 3 * 1048576 + 5 + zero, 1048575];
for (const n of sizes) {
    const b = Buffer.alloc(n);
    console.log(n, b.length, zeros(b));
    b[0] = 7;
    b[b.length - 1] = 9;
    console.log(b[0], b[b.length - 1], b[b.length >> 1]);
}
let total = 0;
for (let i = 0; i < 40; i++) {
    const b = Buffer.alloc(2 * 1048576 + zero);
    total += b[i * 1000] + b.length;
    b[i] = 1;
}
console.log(total);
