// The harness both runtimes run: bench <time|count> <scenario|all> <n> <out dir>.
// time: renders each scenario warm (n/2 untimed renders first, at least 5), then n timed renders,
//       and prints one JSON line with the median and the minimum in ms.
// count: renders the scenario n times with no warm-up and no timing (instruction counts are
//        the difference between two values of n).
// Both write the last HTML to <out dir>/<scenario>.html.

import { tableRows, smallPageData } from "./data.ts";
import { renderScenario } from "./render.ts";
import type { Inputs } from "./render.ts";

export const SCENARIOS = ["small-page", "large-table-1k", "large-table", "deep-tree"];

export function bench(argv: string[], write: (path: string, text: string) => void): void {
  const mode = argv[0];
  const which = argv[1];
  const n = Number(argv[2]);
  const outDir = argv[3];
  const inp: Inputs = { small: smallPageData(), rows1k: tableRows(1000), rows10k: tableRows(10000) };
  for (const scenario of SCENARIOS) {
    if (which != "all" && which != scenario) continue;
    let html = "";
    if (mode == "count") {
      for (let i = 0; i < n; i++) html = renderScenario(scenario, inp);
    } else {
      const warm = Math.max(5, Math.floor(n / 2));
      for (let i = 0; i < warm; i++) html = renderScenario(scenario, inp);
      const times: number[] = [];
      for (let i = 0; i < n; i++) {
        const t0 = performance.now();
        html = renderScenario(scenario, inp);
        times.push(performance.now() - t0);
      }
      times.sort((a: number, b: number): number => a - b);
      const median = times[Math.floor(times.length / 2)];
      console.log("{\"scenario\":\"" + scenario + "\",\"bytes\":" + html.length + ",\"median_ms\":" + median.toFixed(4)
        + ",\"min_ms\":" + times[0].toFixed(4) + ",\"n\":" + n + "}");
    }
    write(outDir + "/" + scenario + ".html", html);
  }
}
