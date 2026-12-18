// The page owns the kill switch even if the worker never answers.
export async function audioPage(context, status=()=>{}) {
  await context.audioWorklet.addModule(new URL('./audio-processor.js',import.meta.url));
  const node=new AudioWorkletNode(context,'audio-output',{outputChannelCount:[2]});
  const worker=new Worker(new URL('./audio-worker.js',import.meta.url),{type:'module'});
  const {port1,port2}=new MessageChannel();
  node.port.postMessage(port1,[port1]);
  node.connect(context.destination);
  let pending, serial=0, closed=false, generation=0n;
  function settle(result) {
    if(!pending)return;
    clearTimeout(pending.timer);
    const {resolve}=pending;
    pending=null;
    resolve(result);
  }
  function close(error) {
    if(closed)return;
    closed=true;
    node.disconnect();
    node.port.close();
    worker.terminate();
    settle({error});
    status({error,closed});
  }
  worker.onerror=()=>close('WorkerFailed');
  worker.onmessageerror=worker.onerror;
  node.onprocessorerror=()=>close('ProcessorFailed');
  worker.onmessage=({data})=>{
    if(closed)return;
    if(data.failure)return close('WorkerFailed '+data.failure);
    if(data.ready)return settle(data);
    if(data.serial===undefined){status(data);return;}
    if(data.serial!==pending?.serial)return;
    if(data.answer) {
      const v=new DataView(data.answer.buffer,data.answer.byteOffset);
      if(v.getBigUint64(2,true)!==BigInt(data.serial))return;
      if(data.answer[0]) data.error=new TextDecoder().decode(data.answer.subarray(18));
      else {
        const current=v.getBigUint64(10,true);
        if(current<generation)return;
        generation=current;
        if(pending.op===16 || pending.op===17) {
          const offset=158+v.getUint32(154,true);
          data.measurement={
            job:v.getBigUint64(offset,true),step:v.getBigUint64(offset+8,true),
            next:v.getBigUint64(offset+16,true),remaining:v.getBigUint64(offset+24,true),
            lufs:v.byteLength>offset+32 && v.getUint8(offset+32)?v.getFloat64(offset+33,true):null
          };
        }
      }
    }
    const op=pending.op;
    settle(data);
    if(op===18)close();
    if(data.error || op===16 || op===17)status(data);
  };
  function wait(op) {
    return new Promise(resolve=>{
      const timer=setTimeout(()=>close([11,14,18].includes(op)?'FlushMissing':'WorkerFailed'),5000);
      pending={op,serial,resolve,timer};
    });
  }
  const ready=wait(0);
  worker.postMessage({port:port2,rate:context.sampleRate},[port2]);
  const startup=await ready;
  if(startup.error)throw Error(startup.error);
  function request(op,body=new Uint8Array(),id=generation,document) {
    if(closed)return Promise.resolve({error:'Stopped'});
    if(!(body instanceof Uint8Array) || body.length>16384-19 || (document && (!(document instanceof Uint8Array) || document.length>2**24)))return Promise.resolve({error:'Limit'});
    if(pending) {
      if(op!==18 && op!==14)return Promise.resolve({error:'Busy'});
      settle({error:'Cancelled'});
    }
    const frame=new Uint8Array(19+body.length);
    frame.set([0,1,op]);
    const v=new DataView(frame.buffer);
    v.setBigUint64(3,BigInt(++serial),true);
    v.setBigUint64(11,id,true);
    frame.set(body,19);
    const result=wait(op);
    if(document)document=document.slice();
    worker.postMessage({serial,frame,document},document?[frame.buffer,document.buffer]:[frame.buffer]);
    return result;
  }
  const word=n=>new Uint8Array(BigUint64Array.of(BigInt(n)).buffer);
  const pair=(a,b)=>new Uint8Array([...word(a),...word(b)]);
  const play=(from,frames)=>Number.isInteger(frames)&&frames>=1&&frames<=65536
    ?request(13,pair(from,frames).slice(0,12)):Promise.resolve({error:'Range'});
  return {
    request,close,rate:context.sampleRate,get closed(){return closed;},
    play,seek:at=>request(14,word(at)),stop:()=>request(18),
    command:line=>request(15,new TextEncoder().encode(line)),
    measure:(from,frames)=>request(16,pair(from,frames)),
    resume:(job,step)=>request(17,pair(job,step)),cancel:job=>request(19,word(job))
  };
}
