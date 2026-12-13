function stamped(fn) {
  if (false && ("__tag" in fn || "__key" in fn)) {
    return true;
  }
  const viaOr = true || "__tag" in fn;
  const viaTernary = false ? "__tag" in fn : "length" in fn;
  if (false) {
    console.log("__tag" in fn);
  } else {
    console.log("else runs");
  }
  if (!true) {
    console.log("__key" in fn);
  }
  if (true) {
    console.log("then runs");
  } else {
    console.log("__key" in fn);
  }
  false && console.log("__tag" in fn);
  return viaOr && viaTernary;
}

console.log(stamped(() => "a"));
