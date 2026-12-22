// Node twin of props_accessor_infer.velt.
function signal(target) {
  return target;
}
function withoutOwnerTracking(fn) {
  return fn();
}
function createPropsAccessor(reactiveProps) {
  return reactiveProps;
}
function mount(propsWithModels) {
  const reactiveProps = withoutOwnerTracking(() => signal(propsWithModels));
  const propsAccessor = createPropsAccessor(reactiveProps);
  return `${propsAccessor.name} ${Object.keys(propsAccessor).join(",")}`;
}
console.log(mount({ name: "Ada", id: 1 }));
