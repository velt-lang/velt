import { component, signal, state } from "ui";

interface Task {
  id: number;
  title: string;
  done: boolean;
  tags: string[];
}

/** Changed in place: only the rows whose fields change are shown again. */
const Row = component<{ task: Task; remove: (id: number) => void }>((props) => {
  const { task } = props;
  return () => (
    <li class={task.done ? "done" : "open"}>
      <button class="tick" onClick={() => { task.done = !task.done; }}>{task.title}</button>
      {task.tags.map((t) => <i key={t}>#{t}</i>)}
      <button class="tag" onClick={() => { task.tags.push(`t${task.tags.length + 1}`); }}>+</button>
      <button class="remove" onClick={() => props.remove(task.id)}>x</button>
    </li>
  );
});

export const Nested = component(() => {
  const s = state({
    user: { name: "Ada", age: 36 },
    tasks: [
      { id: 1, title: "Write", done: false, tags: ["now"] },
      { id: 2, title: "Test", done: true, tags: [] as string[] },
    ] as Task[],
  });
  const next = signal(3);
  const remove = (id: number) => {
    s.tasks.splice(s.tasks.findIndex((t) => t.id === id), 1);
  };
  return () => (
    <main>
      <h1>
        {s.user.name}: {s.tasks.filter((t) => t.done).length} of {s.tasks.length} done
      </h1>
      <ul>{s.tasks.map((t) => <Row key={t.id} task={t} remove={remove} />)}</ul>
      <button id="add" onClick={() => { s.tasks.push({ id: next.value, title: `Task ${next.value}`, done: false, tags: [] }); next.value += 1; }}>Add</button>
      <button id="turn" onClick={() => { s.tasks.reverse(); }}>Turn round</button>
      <button id="rename" onClick={() => { s.user.name = "Grace"; }}>Rename</button>
      <button id="older" onClick={() => { s.user.age += 1; }}>Older</button>
    </main>
  );
});
