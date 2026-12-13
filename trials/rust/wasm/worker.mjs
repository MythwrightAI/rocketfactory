// A worker of run-wasm's threads: the same module on the main thread's memory, given over to the pool.
import { workerData } from 'node:worker_threads';

const glue = await import(workerData.glue);
glue.initSync({ module: workerData.module, memory: workerData.memory });
glue.worker();
