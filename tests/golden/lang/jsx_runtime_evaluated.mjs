// The Node twin of jsx_runtime_evaluated.velt (as tsc writes it).
import { jsx as _jsx } from "./_jsx_runtime_evaluated/jsx-runtime.mjs";
import { made, panel } from "./_jsx_runtime_evaluated/panel.mjs";
console.log("main");
console.log(made, panel("p"), _jsx("box", { side: 2 }));
