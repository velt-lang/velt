// The Node twin of tests/golden/lang/module_await_text.velt (the same program without its types).
import { later, x } from "./_module_await_text/m.mjs";
console.log("main", x, "await");
console.log("main again", await later());
