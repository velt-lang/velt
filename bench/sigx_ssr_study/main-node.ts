import { writeFileSync } from "node:fs";
import { bench } from "./bench.ts";

bench(process.argv.slice(2), (path: string, text: string): void => {
  writeFileSync(path, text);
});
