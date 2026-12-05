// Node twin of named_fn_wrapper_throws.velt: the same program with its types removed.
// A named function used where a function type of other parameters is expected is called
// through a wrapper. The wrapper throws what the function throws, not what any function of the
// function's type may: a function type written without `throws` elsewhere in the program, of
// the same shape, holding a closure that throws, adds nothing to it (#3041, sigx's
// hydration-core `.catch(reportAsyncHydrateError)`).
class AppError extends Error {}

// A function type written without `throws`, holding a closure that throws an AppError.
const handlers = [];
handlers.push((e) => {
  throw new AppError("from a handler");
});

// Named functions of the same shape that throw nothing.
function report(err) {
  console.log("reported", err instanceof AppError);
}

function note(err, tag) {
  console.log("noted", tag ?? "untagged", err instanceof AppError);
}

function show(n) {
  console.log("item", n);
}

// One that throws: its wrapper throws that, to the promise or the caller.
function fail(err) {
  throw new AppError("rethrown: " + (err instanceof AppError));
}

async function work() {
  throw new AppError("work failed");
}

async function main() {
  await work().catch(report);
  await work().catch(note);
  [1, 2].forEach(show);
  await work()
    .catch(fail)
    .catch((e) => {
      console.log("caught", e instanceof AppError ? e.message : "?");
    });
  try {
    handlers[0](1);
  } catch (e) {
    console.log("handler threw", e instanceof AppError);
  }
}
main();
