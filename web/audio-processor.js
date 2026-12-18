// One ordered port carries data and barriers. Only consumption or an
// acknowledged discard releases credit, even for a block still in transit.
export class Credit {
  constructor(rate) {
    this.low = Math.floor(rate / 10);
    this.high = Math.floor(rate / 5);
    this.left = this.high;
    this.generation = 0;
    this.pending = null;
    this.consumed = 0;
  }
  take(n) {
    if (this.pending !== null || !Number.isInteger(n) || n <= 0 || n > this.left) throw Error('Credit');
    this.left -= n;
  }
  flush(port, generation) {
    if (this.pending !== null || generation <= this.generation) throw Error('StaleGeneration');
    this.pending = generation;
    port.postMessage({flush:generation});
  }
  receive({generation, consumed, discarded, through}) {
    if (discarded !== undefined) {
      if (this.pending === null || generation !== this.pending || discarded !== this.high - this.left) throw Error('FlushMissing');
      this.generation = generation;
      this.consumed = 0;
      this.pending = null;
      this.left = this.high;
    } else {
      if (generation !== this.generation || !Number.isInteger(consumed) || consumed <= 0 ||
          through !== this.consumed + consumed || consumed > this.high - this.left) throw Error('Credit');
      this.consumed = through;
      this.left += consumed;
    }
  }
}

export class Queue {
  constructor(port, rate) {
    this.port = port;
    this.high = Math.floor(rate / 5);
    // Even a stream of one-frame messages needs no array shifts or
    // resizing in process(). A flush clears references before its ack.
    this.blocks = new Array(this.high);
    this.head = this.count = this.through = 0;
    this.generation = this.frames = this.offset = 0;
    this.held = true;
    port.onmessage = ({data}) => this.accept(data);
  }
  accept(m) {
    if (m.flush > this.generation) {
      this.generation = m.flush;
      this.blocks.fill(null);
      this.head = this.count = this.through = this.offset = 0;
      this.port.postMessage({generation:m.flush, discarded:this.frames});
      this.frames = 0;
      this.held = true;
      this.run = null;
    } else if (m.generation === this.generation) {
      if (m.held !== undefined) { this.held = m.held; return; }
      const n = m.channels[0].length;
      if (!n || this.frames + n > this.high || m.channels.some(c => c.length !== n)) throw Error('Credit');
      this.frames += n;
      this.blocks[(this.head + this.count++) % this.high] = m.channels;
      // A suspended offline context must be able to confirm admission before
      // the first process() call. No audio clock or consumption is required.
      this.port.postMessage({generation:this.generation, accepted:m.serial, frames:n});
    }
  }
  process(outputs) {
    const out = outputs[0];
    const generation = this.generation;
    for (const plane of out) plane.fill(0);
    let i = 0;
    while (i < out[0].length && this.count) {
      const block = this.blocks[this.head];
      const n = Math.min(out[0].length-i, block[0].length-this.offset);
      for (let c=0;c<out.length;c++) {
        const src = block[c] ?? block[0];
        for (let j=0;j<n;j++) out[c][i+j] = src[this.offset+j];
      }
      this.offset += n;
      i += n;
      this.run = null;
      if (this.offset === block[0].length) {
        this.blocks[this.head] = null;
        this.head = (this.head + 1) % this.high;
        this.count--;
        this.offset = 0;
      }
    }
    if (i) {
      this.frames -= i;
      this.through += i;
      this.port.postMessage({generation, consumed:i, through:this.through});
    }
    const state = this.held ? 'held' : 'underflow';
    if (i < out[0].length && this.run !== state) {
      this.run = state;
      this.port.postMessage({generation,state});
    }
    return true;
  }
}

if (typeof registerProcessor === 'function') {
  registerProcessor('audio-output', class extends AudioWorkletProcessor {
    constructor() {
      super();
      this.port.onmessage = ({data}) => { this.queue = new Queue(data, sampleRate); };
    }
    process(_, outputs) { return this.queue?.process(outputs) ?? true; }
  });
}
