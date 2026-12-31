import { lines } from "velt/process";
import { App } from "./App";
import { Terminal } from "./screen";

/** The keys come as words, `echo tab enter | terminal`: std has no way yet to read single keys. */
async function main() {
  const t = new Terminal(<App />);
  console.log(t.paint());
  for await (const line of lines()) {
    for (const key of line.split(" ")) {
      const before = t.live.renders;
      t.key(key);
      console.log(`\n-- ${key}: ${t.live.renders - before} rendered\n${t.paint()}`);
    }
  }
}
