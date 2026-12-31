// {count.value} in a component's body: the development build must say so, once, and nothing else.
import { computed, hydrate, signal } from "ui";

function Counter() {
  const count = signal(1);
  const twice = computed(() => count.value * 2);
  const first = count.peek();
  return (
    <button onClick={() => (count.value += 1)}>
      {count.value}|{count}|{twice}|{first}
    </button>
  );
}

hydrate(() => <Counter />, document.getElementById("app")!);
