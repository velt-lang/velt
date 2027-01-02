// Whether the files velt writes beside a module run through without waiting: `require` takes no module
// that has an `await` at its top, or imports one that has.
import { createRequire } from "node:module";

const load = createRequire(import.meta.url);
for (const file of ["velt_web.mjs", "velt_threads.mjs"]) {
  try {
    console.log(file, typeof load(`./${file}`).runVelt);
  } catch (error) {
    console.log(file, error.code);
  }
}
// node 22 warns that `require` of a module is new.
process.removeAllListeners("warning");
