import { numeric } from "velvet/core";
import { component } from "velvet/web";
import { List } from "./list";

export const App = component(({ signal, root, onMounted, useData }) => {
  const year = signal(1969);
  const form = signal({ name: "", news: true });
  const late = useData(["reviews", 1], async () => ["good"], { late: true });
  onMounted(() => root.focus());
  return () => (
    <main>
      <List books={[{ id: 1, title: "Kindred" }]} slots={{ row: (b) => <b>{b.title}</b> }}>
        <p>end</p>
      </List>
      <input model={numeric(year)} onInput={(e) => { form.name = e.currentTarget.value; }} />
      {late.match({ pending: () => <p>…</p>, ready: (all) => <p>{all.length}</p> })}
      {/* @ts-expect-error: no such slot */}
      <List books={[]} slots={{ rows: () => "x" }} />
      {/* @ts-expect-error: a book is missing its title */}
      <List books={[{ id: 1 }]} />
      {/* @ts-expect-error: a page has no such tag */}
      <view />
    </main>
  );
});
