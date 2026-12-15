// The Node twin of tests/golden/lang/any_union_literal_fields.velt (the same program without
// its types).
class IdleCell {
  state = "idle";
  hasValue = false;
  refresh() {
    return 1;
  }
}
class ReadyCell {
  state = "ready";
  hasValue = true;
  constructor(value) {
    this.value = value;
  }
  refresh() {
    return 2;
  }
}
class FailedCell {
  state = "errored";
  hasValue = false;
  constructor(error) {
    this.error = error;
  }
  refresh() {
    return 3;
  }
}
class StaleCell {
  state = "errored";
  hasValue = true;
  constructor(error, value) {
    this.error = error;
    this.value = value;
  }
  refresh() {
    return 4;
  }
}

function showCell(s) {
  if (s.state === "errored") {
    return s.hasValue ? `stale ${s.error} ${s.value} ${s.refresh()}` : `failed ${s.error} ${s.refresh()}`;
  }
  return s.hasValue ? `${s.state} ${s.value} ${s.refresh()}` : `${s.state} ${s.refresh()}`;
}

function cellOf(engine) {
  return engine;
}

function show(s) {
  if (s.state === "errored") {
    return s.hasValue ? `stale ${s.error} ${s.value}` : `failed ${s.error}`;
  }
  return s.hasValue ? `${s.state} ${s.value}` : s.state;
}

function stateOf(engine) {
  return engine;
}

function main() {
  const cells = [new IdleCell(), new ReadyCell(7), new FailedCell("boom"), new StaleCell("late", 5)];
  for (const c of cells) {
    console.log(showCell(cellOf(c)));
  }
  const waiting = { state: "idle", hasValue: false };
  const done = { state: "ready", value: 7, hasValue: true };
  const failed = { state: "errored", error: "boom", value: null, hasValue: false };
  const stale = { state: "errored", error: "late", value: 5, hasValue: true };
  const states = [waiting, done, failed, stale];
  for (const s of states) {
    console.log(show(stateOf(s)));
  }
  console.log(show(stateOf({ state: "ready", value: 3, hasValue: true })));
}

main();
