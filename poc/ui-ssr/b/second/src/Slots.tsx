import { component, signal, type Child } from "ui";

/** A list that asks its user how a row looks (a slot with a value), with named slots and fallbacks. */
function Listing<T>(props: {
  items: T[];
  row: (item: T, index: number) => Child;
  head?: Child;
  empty?: Child;
}) {
  return (
    <section class="listing">
      <header>{props.head ?? <i>No title</i>}</header>
      {props.items.length === 0 ? <p class="empty">{props.empty ?? "Nothing here"}</p> : <ol>{props.items.map((x, i) => <li key={i}>{props.row(x, i)}</li>)}</ol>}
    </section>
  );
}

/** The slot between the tags, shown twice or not at all. */
const Twice = component<{ on: boolean; children: Child }>((props) => () => (
  <div class="twice">
    {props.on && props.children}|{props.children}
  </div>
));

export const Slots = component(() => {
  const names = signal(["Ada", "Grace"]);
  const on = signal(true);
  const stars = signal(1);
  return () => (
    <main>
      <Listing items={names.value} head={<b>{names.value.length} people</b>} row={(name, i) => <span class="person">{i + 1}. {name} {"*".repeat(stars.value)}</span>} />
      <Listing items={[] as string[]} row={(name) => <span>{name}</span>} />
      <Listing items={[] as number[]} empty={<em>Come back later</em>} row={(n) => <span>{n}</span>} />
      <Twice on={on.value}>
        <u>{stars.value}</u>
      </Twice>
      <button id="add" onClick={() => { names.value = [...names.value, "Edsger"]; }}>Add</button>
      <button id="star" onClick={() => { stars.value += 1; }}>Star</button>
      <button id="once" onClick={() => { on.value = !on.value; }}>Once</button>
    </main>
  );
});
