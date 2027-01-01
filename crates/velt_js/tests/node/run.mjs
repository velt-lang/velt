// Runs the modules given, one after another, and writes what each prints as one JSON array.
import { format } from "node:util";
import { pathToFileURL } from "node:url";

const all = [];
let printed;
console.log = (...args) => {
  printed += format(...args) + "\n";
};
for (const file of process.argv.slice(2)) {
  printed = "";
  try {
    const module = await import(pathToFileURL(file));
    await module.main?.();
  } catch (e) {
    printed += `!${e}\n`;
  }
  await new Promise((done) => setTimeout(done));
  all.push(printed);
}
process.stdout.write(JSON.stringify(all));
