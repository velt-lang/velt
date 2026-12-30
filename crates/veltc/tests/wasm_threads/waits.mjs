// Runs a module that never ends, and doesn't wait for it.
import { readFileSync } from "node:fs";
import { runVelt } from "./velt_web.mjs";

runVelt(readFileSync(process.argv[2]));
