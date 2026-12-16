// Node twin of closure_capture_changed_attach.velt.
function makeTopic(name, namespace) {
  let subs = [];
  return {
    get name() {
      return name;
    },
    get namespace() {
      return namespace;
    },
    get count() {
      return subs.length;
    },
    subscribe(h) {
      subs.push(h);
      h("joined");
      return {
        unsubscribe: () => {
          subs = subs.filter((s) => s !== h);
        },
      };
    },
    publish(d) {
      for (const s of subs.slice()) {
        s(d);
      }
    },
  };
}

function subscribeTopics(topics, handler) {
  const attached = new Map();
  const attach = (topic) => {
    if (attached.has(topic)) {
      return;
    }
    attached.set(
      topic,
      topic.subscribe((data) =>
        handler(data, { namespace: topic.namespace ?? "", name: topic.name, count: topic.count }),
      ),
    );
  };
  for (const t of topics) {
    attach(t);
  }
  attach(topics[0]);
  return attached;
}

function main() {
  const log = [];
  const a = makeTopic("a", "app");
  const b = makeTopic("b", undefined);
  const both = subscribeTopics([a, b], (d, m) => log.push(`${m.namespace}/${m.name}:${d}:${m.count}`));
  const second = subscribeTopics([b], (d, m) => log.push(`2 ${m.name}:${d}:${m.count}`));
  a.publish("x");
  b.publish("y");
  both.get(b)?.unsubscribe();
  b.publish("z");
  second.get(b)?.unsubscribe();
  console.log(log.join(" "));
  console.log(a.count, b.count, both.size, second.size);
}

main();
