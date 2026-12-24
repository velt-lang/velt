// Node twin of response_json_any.velt.
async function main() {
  const data = await new Response('{"items":[1,{"n":2}],"next":null}').json();
  console.log(data.items.length, data.items[1].n + 1, data.next, data.missing === void 0);
  const body = await new Request("http://localhost/", { method: "POST", body: "[1,2]" }).json();
  console.log(body, Array.isArray(body));
  const text = await new Response('"text"').json();
  console.log(typeof text === "string" ? text.length : -1);
  try {
    await new Response("{").json();
  } catch (e) {
    console.log(e instanceof SyntaxError);
  }
}
await main();
