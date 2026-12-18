import init, {AudioPlayer} from './rocketfactory_wasm.js';
import {Credit} from './audio-processor.js';

let deferred;
let player, port, credit, pending, staged=false, playing=false;
let cursor=0n, sourceRate, outputRate, channels;
const send = data => self.postMessage(data);
const fail = error => send({failure:String(error)});
const hold = held => port.postMessage({held,generation:credit.generation});
function progress() {
  const queued=credit.high-credit.left;
  send({position:cursor*BigInt(sourceRate)/BigInt(outputRate),queued,
        refill:playing && !staged && credit.pending===null && queued<=credit.low});
}
function received({data}) {
  if (data.state) {
    if (data.generation===credit.generation) send({state:data.state});
    return;
  }
  // Receipt is neither consumption nor discard. Keep every frame charged.
  if (data.accepted !== undefined) {
    if (pending?.frames && data.generation === credit.generation &&
        data.accepted === pending.serial && data.frames === pending.frames) {
      pending.accepted = data.accepted;
      complete();
    }
    return;
  }
  credit.receive(data);
  if (data.consumed) {
    cursor+=BigInt(data.consumed);
    progress();
  } else {
    cursor=pending.at;
    playing=false;
    complete();
  }
}
function complete() {
  send(pending);
  pending=null;
  if (deferred) {
    const next=deferred;
    deferred=null;
    // The page may have cancelled this barrier before learning its new
    // generation. Apply the queued transport command to the acknowledged one.
    new DataView(next.frame.buffer).setBigUint64(11,BigInt(credit.generation),true);
    self.onmessage({data:next});
  }
}
self.onmessage=async ({data})=>{
  try {
    if (data.port) {
      port=data.port;
      outputRate=data.rate;
      credit=new Credit(outputRate);
      port.onmessage=received;
      await init();
      player=new AudioPlayer();
      send({ready:true});
      return;
    }
    if(pending) {
      // Seek or stop can supersede a play or flush awaiting its receipt.
      deferred=data;
      return;
    }
    const {frame,serial,document}=data;
    const op=frame[2];
    const view=new DataView(frame.buffer,frame.byteOffset,frame.byteLength);
    if (op===1 && !staged && frame.length>=35 && view.getUint32(31,true)!==outputRate) {
      send({serial,error:'Rate: context rate mismatch.'}); return;
    }
    let frames=0;
    if (op===13 && !staged && frame.length===31) {
      frames=view.getUint32(27,true);
      if (!frames || frames>credit.left || frames>65536) {
        send({serial,error:'Credit: block exceeds available output frames.'});return;
      }
      credit.take(frames);
    }
    const answer=player.answer(frame);
    const reply={serial,answer};
    if (answer[0]) {
      credit.left+=frames; // no block produced
      if(staged) { staged=false; hold(!playing); }
      if(op===13 && new TextDecoder().decode(answer.subarray(18)).startsWith('PastBudget')) {
        playing=false; hold(true);
      }
      send(reply);
      if(playing && !staged && op!==13)progress();
      return;
    }
    if (op===1) {
      staged=true;hold(true);
      if(document) {
        try { player.document(view.getBigUint64(11,true),document); }
        catch(error) { staged=false;hold(!playing);send({serial,error:String(error)});return; }
      }
    }
    if (op===12) { staged=false;hold(!playing); }
    if ([11,14,18].includes(op)) {
      if(op===11) {
        sourceRate=new DataView(answer.buffer,answer.byteOffset).getUint32(50,true);
        channels=answer[58];
      }
      staged=false;
      pending={...reply,at:op===14?view.getBigUint64(19,true):0n};
      credit.flush(port,Number(new DataView(answer.buffer,answer.byteOffset).getBigUint64(10,true)));
      return;
    }
    if(op===13) {
      const size=frames*4;
      const start=answer.length-size*channels;
      const planes=Array.from({length:channels},(_,i)=>new Float32Array(answer.slice(start+i*size,start+(i+1)*size).buffer));
      playing=true;
      hold(false);
      port.postMessage({generation:credit.generation,channels:planes,serial},planes.map(x=>x.buffer));
      reply.detached=planes.every(x=>x.byteLength===0);
      // Detachment alone says nothing about delivery on the other port.
      pending={serial,answer:answer.slice(0,start),detached:reply.detached,frames};
      return;
    }
    send(reply);
    if(op===12 && playing)progress();
  } catch(error) { fail(error); }
};
