// The Node twin of tests/golden/lang/never_arg_print.velt; its .out is what Node 22 prints.
let acc = 0;
function boom() {
  acc++;
  throw new Error("boom " + acc);
}
function show(w, e) {
  console.log(w, (e).message, acc);
}

function numberAfter() {
  try { console.log(boom(), acc); } catch (e) { show("number", e); }
}
function boolAfter() {
  try { console.log("x", boom(), true, acc > 0); } catch (e) { show("bool", e); }
}
function integerAfter() {
  try { console.log(boom(), acc, 7); } catch (e) { show("integer", e); }
}
function templateAfter() {
  try { console.log(`${boom()} ${acc}`); } catch (e) { show("template", e); }
}
function formatted() {
  try { console.log("%d %d", boom(), acc); } catch (e) { show("format", e); }
  try { console.log("%d", boom()); } catch (e) { show("format one", e); }
  try { console.log("%s %i %f", acc, boom(), acc); } catch (e) { show("format later", e); }
}
function converted() {
  try { console.log(Number(boom())); } catch (e) { show("Number", e); }
  try { const n = Number(boom()) + 1; console.log(n); } catch (e) { show("Number sum", e); }
}
function* lines() {
  yield 1;
  console.log(boom(), acc, false);
  yield 2;
}
function generator() {
  try {
    for (const v of lines()) console.log("yield", v);
  } catch (e) {
    show("generator", e);
  }
}
function neverVariable(e) {
  console.log("never", e, acc, 1.5, true);
}

numberAfter();
boolAfter();
integerAfter();
templateAfter();
formatted();
converted();
generator();
if (acc < 0) neverVariable(boom());
console.log("end", acc);
