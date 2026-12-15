// Node twin of closure_capture_changed_receiver.velt.
function makeTopic(name) {
  const subs = [];
  return {
    get name() {
      return name;
    },
    get count() {
      return subs.length;
    },
    publish(d) {
      for (const h of subs) {
        h(d);
      }
    },
    subscribe(h) {
      subs.push(h);
      h("joined");
      return {
        unsubscribe: () => {
          const i = subs.indexOf(h);
          if (i >= 0) {
            subs.splice(i, 1);
          }
        },
      };
    },
  };
}
class Bus {
  handlers = [];
  add(h) {
    this.handlers.push(h);
    return this.handlers.length;
  }
}
function attachAll(topics, log) {
  const attached = new Map();
  const attach = (topic) => {
    attached.set(topic, topic.subscribe((d) => {
      log.push(`${topic.name}:${d}:${topic.count}`);
    }));
  };
  topics.forEach(attach);
  return attached;
}
const log = [];
const a = makeTopic("a");
const b = makeTopic("b");
const subs = attachAll([a, b], log);
a.publish("x");
subs.get(a).unsubscribe();
a.publish("y");
b.publish("z");
console.log(log.join(" "), a.count, b.count);
const bus = new Bus();
console.log(bus.add(() => `${bus.handlers.length} handlers`), bus.handlers[0]());
