// Each case rendered as a value (today's lowering) and written straight to the output: the
// markup must be the same. Written, the expressions run in source order, as in TypeScript; as a
// value they do too, but for a text after a component ("Chosen"): a template's texts run first.
import { Await, component, computed, For, Match, Show, signal, type Child, type Element } from "ui";
import { Cx, renderNow } from "ui/render";

class Log {
  seen: string[] = [];
  see<T>(name: string, value: T): T {
    this.seen.push(name);
    return value;
  }
}

function Texts({ log }: { log: Log }) {
  const it = "it's";
  return (
    <p title={log.see("title", "a \"b\" & 'c'")} data-n={log.see("n", 3)} class="it's" hidden={log.see("hidden", false)}>
      it's &lt; {log.see("x", "<x> & 'y'")} {log.see("num", 1.5)}
      {log.see("null", null)}
      {true}
      {it}
      {""}!
    </p>
  );
}

function Pieces({ log }: { log: Log }) {
  const s: string | undefined = undefined;
  return (
    <a href={`/a?b=1&c=${log.see("q", "<&'\"")}&n=${log.see("k", 7)}&f=${log.see("b", true)}${1 + 1}`} title={s} class={`it's`}>
      {`t${log.see("t", "<i>")}`}
    </a>
  );
}

function Lists({ log }: { log: Log }) {
  const rows = [{ k: "a", v: 1 }, { k: "b", v: 2 }];
  return (
    <ul>
      {rows.map((r) => (
        <li class={r.k}>{log.see(`v${r.v}`, r.v)}</li>
      ))}
      {rows.map(({ k, v }) => (
        <>
          {k}
          <b>{v}</b>
        </>
      ))}
      {rows.map((r, i) => (
        <i>
          {i}
          {r.k}
        </i>
      ))}
      {Array.from({ length: log.see("len", 3) }, (_, i) => (
        <u>{i * 2}</u>
      ))}
      {Array.from({ length: 2 }, () => (
        <Leaf n={5} />
      ))}
      {rows.map((r) => r.k).join("-")}
    </ul>
  );
}

function Leaf({ n }: { n: number }) {
  return n > 4 ? <s>{n}</s> : null;
}

function Early({ log }: { log: Log }) {
  if (log.seen.length > 100) {
    return <b>never</b>;
  }
  for (const n of [1, 2]) {
    if (n === 2) {
      return <em>{log.see("early", n)}</em>;
    }
  }
  return null;
}

function Chosen({ log }: { log: Log }) {
  const yes = log.see("yes", true);
  const none = log.see("none", 0);
  const kept = <b>{log.see("kept", "kept")}</b>;
  return (
    <div>
      {yes ? <i>1</i> : <i>2</i>}
      {yes && <i>{log.see("and", 3)}</i>}
      {!yes && <i>4</i>}
      {none > 0 ? "text" : null}
      {yes ? "te'xt" : <i>5</i>}
      {kept}
      <br />
      <Leaf n={log.see("four", 4)} />
      <Leaf n={log.see("five", 5)} />
      {log.see("last", "last")}
    </div>
  );
}

function Frame(props: { foot: Element; children: Child }) {
  return (
    <section>
      {props.children}
      {props.foot}
      {props.foot}
    </section>
  );
}

function Nested({ log }: { log: Log }) {
  const count = signal(2);
  const twice = computed(() => count.value * 2);
  return (
    <Frame foot={<small>{log.see("foot", "f")}</small>}>
      <p>
        {count} {twice} {computed(() => `<${count.value}>`)}
        <button disabled={signal(true)} onClick={() => {
            log.see("never", 0);
          }}>
          b
        </button>
      </p>
    </Frame>
  );
}

function Controls({ log }: { log: Log }) {
  const list = signal(["x", "y"]);
  const on = signal(true);
  return (
    <>
      <For each={list} by={(s) => s}>
        {(s) => (s === "x" ? <li>{log.see(s, s)}</li> : <Leaf n={9} />)}
      </For>
      <Show when={on} else={() => <i>off</i>}>
        {() => <i>on</i>}
      </Show>
      <Show when={computed(() => !on.value)} else={() => <i>off</i>}>
        {() => <i>on</i>}
      </Show>
      <Match on={list}>
        {(l) => {
          switch (l.length) {
            case 2:
              return <b>two</b>;
            default:
              return <b>{l.length}</b>;
          }
        }}
      </Match>
    </>
  );
}

let bad = 0;
function same(name: string, value: (log: Log) => Element, written: (log: Log) => Element, wanted: string, order: string): void {
  const [a, b] = [new Log(), new Log()];
  const x = renderNow(value(a), new Cx());
  const y = renderNow(written(b), new Cx());
  const runs = b.seen.join(" ");
  if (x !== y || !y.startsWith(wanted) || runs !== order || (name !== "Chosen" && a.seen.join(" ") !== order)) {
    bad++;
    console.log(`${name} differs\n  value   ${x}\n  written ${y}\n  runs    ${runs}`);
  }
}

function main() {
  same("Texts", (log) => <Texts log={log} />, (log) => component(() => <Texts log={log} />), "<p title=\"a &quot;b&quot; &amp; &#39;c&#39;\" data-n=\"3\" class=\"it&#39;s\">it&#39;s &lt; ", "title n hidden x num null");
  same("Pieces", (log) => <Pieces log={log} />, (log) => component(() => <Pieces log={log} />), "<a href=\"/a?b=1&amp;c=&lt;&amp;&#39;&quot;&amp;n=7&amp;f=true2\" class=\"it&#39;s\">t&lt;i&gt;</a>", "q k b t");
  same("Lists", (log) => <Lists log={log} />, (log) => component(() => <Lists log={log} />), "<ul><li class=\"a\">1</li><li class=\"b\">2</li>a<b>1</b>b<b>2</b><i>0a</i>", "v1 v2 len");
  same("Early", (log) => <Early log={log} />, (log) => component(() => <Early log={log} />), "<em>2</em>", "early");
  same("Chosen", (log) => <Chosen log={log} />, (log) => component(() => <Chosen log={log} />), "<div><i>1</i><i>3</i>te&#39;xt<b>kept</b><br><s>5</s>last</div>", "yes none kept and four five last");
  same("Nested", (log) => <Nested log={log} />, (log) => component(() => <Nested log={log} />), "<section><p>2 4 &lt;2&gt;<button disabled>b</button></p><small>f</small><small>f</small></section>", "foot");
  same("Controls", (log) => <Controls log={log} />, (log) => component(() => <Controls log={log} />), "<li>x</li><s>9</s><i>on</i><i>off</i><b>two</b>", "x");
  console.log(bad === 0 ? "7 cases: the same markup as a value and written, the expressions in source order" : `${bad} differ`);
}
