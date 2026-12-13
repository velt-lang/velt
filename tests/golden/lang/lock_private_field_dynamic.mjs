// The Node twin of tests/golden/lang/lock_private_field_dynamic.velt; its .out is what Node 22 prints.
// A class whose lock is held in a private `#` field (an `AbortSignal`, a `Request` holding one)
// converts to `unknown` and `any`: nothing read through those reaches a `#` field, so the
// lock is read only by the class's own methods, as in JavaScript.
function scoped (source, fn) {
  console.log(typeof source, source instanceof Request, source instanceof AbortSignal);
  return fn();
}
const controller = new AbortController();
const signal = controller.signal;
const u = signal;
console.log(scoped(u, () => "ran"));
console.log((u).aborted);
controller.abort();
console.log((u).aborted, signal.aborted);
const request = new Request("http://example.com/path?q=1");
console.log(scoped(request, () => new URL(request.url).pathname));
const a = request;
console.log(a.method, a.url);
