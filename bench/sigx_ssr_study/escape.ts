// The portable escaper both runtimes run: sigx's escaping of text and attribute values (& < > " ').
// The Velt-only variant (velt-std/escape.ts) re-exports velt/text's byte-level escapeHtml instead.

/** sigx's escaping of text and attribute values: & < > " ' */
export function escapeHtml(s: string): string {
  let i = 0;
  const n = s.length;
  for (; i < n; i++) {
    const c = s.charCodeAt(i);
    if (c == 38 || c == 60 || c == 62 || c == 34 || c == 39) break;
  }
  if (i == n) return s;
  let out = s.substring(0, i);
  let last = i;
  for (; i < n; i++) {
    const c = s.charCodeAt(i);
    let rep = "";
    if (c == 38) rep = "&amp;";
    else if (c == 60) rep = "&lt;";
    else if (c == 62) rep = "&gt;";
    else if (c == 34) rep = "&quot;";
    else if (c == 39) rep = "&#39;";
    else continue;
    if (last < i) out += s.substring(last, i);
    out += rep;
    last = i + 1;
  }
  if (last < n) out += s.substring(last, n);
  return out;
}
