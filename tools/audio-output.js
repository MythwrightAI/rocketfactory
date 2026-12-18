import init,{AudioPlayer} from './rocketfactory_wasm.js';
import {audioPage} from './audio-page.js';
export default init;
export function rf_panic(){return ''}
const u32=n=>new Uint8Array(Uint32Array.of(n).buffer);
const u64=n=>new Uint8Array(BigUint64Array.of(BigInt(n)).buffer);
const bytes=(...xs)=>Uint8Array.from(xs.flatMap(x=>typeof x==='number'?[x]:[...x]));
export async function audio_worker_offline_output(){
  const context=new OfflineAudioContext(2,512,48000);
  const page=await audioPage(context);
  const direct=new AudioPlayer();
  const zeros=new Uint8Array(32);
  const pcm=new Uint8Array(Float32Array.from({length:1024},(_,i)=>.25+i/4096).buffer);
  const meta=bytes(u32(24000),1,u64(1024));
  const hash=new Uint8Array(await crypto.subtle.digest('SHA-256',bytes(meta,pcm)));
  async function ask(op,body,id=0) {
    const expected=direct.answer(bytes(0,1,op,u64(0),u64(id),body));
    const got=await page.request(op,body,BigInt(id));
    if(got.error || expected[0])throw Error(got.error || new TextDecoder().decode(expected.subarray(18)));
    if(op===13 && !got.detached)throw Error('Buffer still owned by worker');
    if(op===13 && got.accepted!==got.serial)throw Error('Missing processor receipt');
    return expected;
  }
  try {
    await ask(1,bytes(u64(2),u32(24000),u32(48000),1,u32(3),u32(1),zeros));
    await ask(2,bytes(u64(1),meta,hash));
    await ask(3,bytes(u64(1),u64(0),u32(pcm.length),pcm));
    await ask(5,bytes(u64(2),u32(24000)));
    await ask(6,u64(3));
    await ask(7,bytes(u64(4),0,u64(1),u64(0),u32(24000),u64(1024),u32(1),u32(1),u64(0),u64(0)));
    const first=await ask(11,bytes());
    // Queue old audio, fail replacement, then succeed by binding the same
    // verified PCM to an equivalent worker-read document. Neither old block
    // may leak into the render after the successful flush.
    await ask(13,bytes(u64(0),u32(64)),1);
    const header=bytes(u64(2),u32(24000),u32(48000),1,u32(0),u32(1),first.slice(18,50));
    async function stage(op,body,doc) {
      const got=await page.request(op,body,9n,doc);
      if(got.error)throw Error(got.error);
      return got;
    }
    await stage(1,header);
    const refused=await page.request(11,bytes(),9n);
    if(!refused.error?.startsWith('OpenIncomplete'))throw Error('Incomplete replacement published');
    await ask(13,bytes(u64(64),u32(64)),1);
    const document=new TextEncoder().encode(JSON.stringify({
      'rocketfactory-timeline':1,next:5,media:[{id:1,name:'pcm',target:'',sound:{rate:24000,count:1024}}],
      sequences:[{id:2,name:'sequence',rate:'25/1',samples:24000,labels:25,
        tracks:[{id:3,name:'sound',kind:'sound',in_step:false,
          items:[{id:4,name:'',media:1,start:'0/1',length:1024}]}]}]
    }));
    await stage(1,header,document);
    await stage(4,bytes(u64(1),meta,hash));
    await stage(11,bytes());
    const measured=await page.measure(0,16);
    if(measured.measurement?.next!==16n)throw Error(measured.error ?? 'Wrong measurement prefix');
    direct.answer(bytes(0,1,14,u64(0),u64(1),u64(0)));
    const answer=await ask(13,bytes(u64(0),u32(512)),2);
    const oracle=new Float32Array(answer.slice(-2048).buffer);
    // play resolves after the processor has queued this generation's block.
    // Render exactly its length so even one late quantum fails the test.
    const out=await context.startRendering();
    const start=out.getChannelData(0).findIndex(x=>x!==0);
    if(start!==0 || !oracle[0])throw Error('Expected marked block at frame zero, found '+start);
    if(import.meta.url.endsWith('audio-canary.js'))oracle[0]+=1;
    for(let c=0;c<2;c++)for(let i=0;i<512;i++){
      if(out.getChannelData(c)[start+i]!==oracle[i])throw Error('wrong rendered sample '+i);
    }
    return '512 exact frames per channel, detached, start '+start;
  } finally {
    direct.free();page.close();
    if(!page.closed)throw Error('Endpoint still open');
  }
}
