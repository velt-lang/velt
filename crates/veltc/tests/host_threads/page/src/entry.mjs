// The page's part and, on worker 0, the host functions: both import this file.
import { modules } from "./velt_modules.mjs";

/** (Not at once, as one that asks the browser for a device: the program waits for it.) */
export default async ({ port }, running) => {
  await new Promise((resolve) => setTimeout(resolve, 20));
  return Object.fromEntries(Object.entries(modules).map(([name, make]) => [name, make({ port, running })]));
};

/** Runs the program in `source`, which is told `says`: what it told the page, and its end. */
export async function run(source, workers, says) {
  const { runVelt } = await import("./velt_threads.mjs");
  const { port1, port2 } = new MessageChannel();
  const told = [];
  port1.onmessage = ({ data }) => {
    if (data.ask) port1.postMessage(says);
    else told.push(`${data.text} (shared ${data.shared})`);
  };
  const code = await runVelt(source, {
    workers,
    host: import.meta.url,
    data: { port: port2 },
    transfer: [port2],
    write: () => {},
  });
  // A message may still be on its way when the program has ended.
  await new Promise((resolve) => setTimeout(resolve, 0));
  port1.close();
  return [...told, `ended ${code}`].join("\n");
}

/** One that ends well, one that panics and one that traps, both inside the page's answer. */
export async function runAll(module) {
  const said = [];
  for (const says of [42, 7, 8]) said.push(await run(module, 3, says));
  return said.join("\n");
}
