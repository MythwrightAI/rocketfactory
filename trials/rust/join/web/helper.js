// One of the pool's threads: the same module on the same memory, given over to rayon until the page closes.
onmessage = async ({ data }) => {
  const glue = await import(data.glue);
  glue.initSync({ module: data.module, memory: data.memory });
  postMessage('ready');
  glue.worker();
};
