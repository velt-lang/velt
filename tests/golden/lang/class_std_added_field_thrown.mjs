// class_std_added_field_thrown.velt in JavaScript.
const get = (v) => (v).label ?? "none";
async function main() {
  try { throw new Error("a"); } catch (e) { (e).label = "caught"; console.log(get(e)); }
  const [r] = await Promise.allSettled([Promise.reject(new Error("b"))]);
  if (r.status === "rejected") { (r.reason).label = "settled"; console.log(get(r.reason)); }
  await Promise.reject(new Error("c")).catch((e) => { (e).label = "handler"; console.log(get(e)); });
}
await main();
