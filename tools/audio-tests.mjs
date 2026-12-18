import assert from 'node:assert/strict';
import {Credit, Queue} from '../web/audio-processor.js';

function fixture() {
  const messages = [];
  const credit = new Credit(8000);
  const q = new Queue({postMessage:m=>messages.push(m)},8000);
  let serial=0;
  function post(n,generation=0) {
    const before=messages.length;
    q.accept({generation,serial:++serial,channels:[new Float32Array(n).fill(.5)]});
    if (generation===q.generation) {
      assert.deepEqual(messages.pop(),{generation,accepted:serial,frames:n});
    }
    assert.equal(messages.length,before);
  }
  function render(n=128) {
    const a = new Float32Array(n).fill(1);
    q.process([[a]]);
    return a;
  }
  return {q,messages,credit,post,render};
}
const tests = {
  delayed({credit,post,render,messages}) {
    credit.take(1600);
    assert.throws(()=>credit.take(1),/Credit/);
    post(1600);
    assert.equal(render()[0],.5);
    assert.throws(()=>credit.take(1),/Credit/);
    const ack=messages.shift();
    credit.receive(ack);
    assert.equal(credit.left,128);
    assert.throws(()=>credit.receive(ack),/Credit/);
    credit.take(128);
    post(128);
    assert.throws(()=>post(1),/Credit/);
  },
  stale({q,post,render}) {
    q.accept({flush:1});
    post(128);
    assert.equal(render()[0],0);
  },
  flush({credit,q,post,render,messages}) {
    credit.take(256);
    post(256);
    render();
    credit.flush({postMessage:m=>q.accept(m)},1);
    assert.equal(q.count,0);
    assert.equal(q.offset,0);
    assert.throws(()=>credit.take(1),/Credit/);
    credit.receive(messages.shift());
    credit.receive(messages.shift());
    assert.equal(credit.left,1600);
    assert.equal(render()[0],0);
  },
  underflow({q,post,render,messages}) {
    q.accept({held:false,generation:0});
    assert.ok(render().every(x=>x===0));
    render();
    post(1);
    render();
    assert.equal(messages.filter(m=>m.state==='underflow').length,2);
  },
  teardown({q,post,render,messages}) {
    post(128);
    q.accept({held:true,generation:0});
    assert.equal(render()[0],.5);
    render();
    assert.equal(messages.at(-1).state,'held');
    q.accept({held:false,generation:0});
    post(128);
    assert.equal(render()[0],.5);
    post(128);
    q.accept({flush:2});
    assert.ok(render().every(x=>!x));
    assert.equal(q.frames,0);
  }
};
if (process.argv.includes('--canary')) {
  const {post,render}=fixture();
  post(1);
  assert.equal(render()[0],1,'wrong process sample');
} else {
  for (const [name,test] of Object.entries(tests)) {
    test(fixture());
    if(name==="teardown")await pageFailures();
    console.log(name);
  }
}

// Drive the page side without a device. A cancelled request must not settle
// a later seek even if its worker reports success after cancellation.
async function pageFailures() {
  const {audioPage}=await import('../web/audio-page.js');
  let worker, node;
  globalThis.AudioWorkletNode=class {
    constructor() {node=this;this.port={postMessage:p=>p.close(),close(){}};}
    connect() {}
    disconnect(){ this.disconnected=true; }
  };
  globalThis.Worker=class {
    constructor(){worker=this;}
    postMessage(m){
      if(m.port){m.port.close();queueMicrotask(()=>this.onmessage({data:{ready:true}}));}
    }
    terminate(){ this.ended=true; }
  };
  const context={sampleRate:48000,audioWorklet:{async addModule(){}}};
  const page=await audioPage(context);
  const old=page.play(0,512);
  const seek=page.seek(20);
  assert.equal((await old).error,'Cancelled');
  worker.onmessage({data:{serial:1,error:'late'}});
  worker.onerror();
  assert.equal((await seek).error,'WorkerFailed');
  assert.ok(worker.ended && node.disconnected && page.closed);
  const other=await audioPage(context);
  const pending=other.stop();
  node.onprocessorerror();
  assert.equal((await pending).error,'ProcessorFailed');
  assert.ok(worker.ended && node.disconnected);
  const stalled=await audioPage(context);
  const timer=globalThis.setTimeout;
  try {
    globalThis.setTimeout=callback=>{queueMicrotask(callback);return 0;};
    assert.equal((await stalled.seek(0)).error,'FlushMissing');
    assert.ok(worker.ended && node.disconnected);
  } finally {globalThis.setTimeout=timer;}
}
