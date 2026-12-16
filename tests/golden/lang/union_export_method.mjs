// The Node twin of tests/golden/lang/union_export_method.velt; its .out is what Node 22 prints.
export const IDLE = (() => {
  const cell = { state: "idle", refresh: () => "refreshed" };
  return cell;
})();
export const READY = { state: "ready", refresh: () => "again" };

console.log(IDLE.refresh());
console.log(IDLE.refresh());
for (let i = 0; i < 3; i++) {
  console.log(i, READY.refresh(), IDLE.refresh());
}
console.log(IDLE.state, READY.state);
