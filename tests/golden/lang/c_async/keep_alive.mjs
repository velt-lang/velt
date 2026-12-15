// The Node twin of tests/golden/lang/c_async/keep_alive.velt: requests of Node's thread pool
// (`fs.promises`, which libuv runs on its threads as an async C call runs on its library's)
// keep the process alive after the module's code ends, and their continuations run then. Its
// .out is what Node 22 prints.
import { promises as fs } from "node:fs";

const a = fs.stat(".").then(() => 7);
const b = fs.access(".").then(() => 4);
Promise.all([a, b]).then(([x, y]) => console.log(`after main: ${x} ${y}`));
console.log("main returns");
