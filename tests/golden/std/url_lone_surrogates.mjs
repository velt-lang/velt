// The Node twin of url_lone_surrogates.velt: its output is url_lone_surrogates.out.
const high = "a\ud800b";
const low = "\udc00";
const p = new URLSearchParams();
p.append(high, low);
p.append("é", "日😀" + "\ud83d");
console.log(p.toString());
for (const s of [high, low, "x".repeat(30) + "\ud83d" + "é", "é".repeat(20) + "\ude00"]) {
  console.log(new URL("http://h/" + s + "?q=" + s + "#" + s).href);
}
const q = new URLSearchParams("a=%ED%A0%80&b=%F0%9F%98%80%FF&c=" + "%C3%A9".repeat(20) + "%E2%82");
console.log(q.get("a"), q.get("b"), q.get("c"));
console.log(decodeURIComponent("%E6%97%A5%F0%9F%98%80" + "%C3%A9".repeat(12)));
for (const s of ["%ED%A0%BD", "%C3", "%C3%A9".repeat(12) + "%FF"]) {
  try {
    console.log(decodeURIComponent(s));
  } catch (e) {
    console.log(e.name);
  }
}
console.log(new TextEncoder().encode(high + low).join(","));
console.log(btoa("é\u00ff"), atob("6f8=").length, atob("6f8=") == "é\u00ff");
for (const s of [high, "日"]) {
  try {
    console.log(btoa(s));
  } catch (e) {
    console.log("btoa", e.name);
  }
  try {
    console.log(atob(s));
  } catch (e) {
    console.log("atob", e.name);
  }
}
