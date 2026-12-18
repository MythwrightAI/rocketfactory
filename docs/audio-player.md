# Audio player version 1

The pipe uses the host's usual u32 length. The page adapter supplies the same
payload to the audio worker without that length. All numbers below are little
endian. Unsuffixed ids, positions and counts are u64. Hashes are the 32 bytes
of core ContentHash. A request is at most 16 KiB including its 19-byte header.

The header is zero, version 1 and opcode (one byte each), request id and scope id.
Scope is an open id chosen by the caller through finish or abort. Otherwise it is
the playback generation, initially 0. Finish, seek and audio stop each advance it.
A reply is status (0 ok or 1 refused), zero, request id and generation, then
the payload below or an origin and sentence in UTF-8. A short header lacking
the id gets id 0. A host framing error stays status 1 and plain text.
Malformed or unrelated input discards a stage. Closing the pipe releases both
revisions. Use the host's text stop to exit.

| Opcode | Payload |
|---|---|
| 1 open | root sequence id, sequence and output Hz (u32 each), channels (u8), edit and binding counts (u32 each), revision hash (all zero to omit) |
| 2 source | media id, Hz (u32), channels (u8), frames, source hash |
| 3 PCM | media id, byte offset, byte length (u32), whole f32 samples in channel order |
| 4 reuse | same as source, referring to a verified live allocation |
| 5 sequence | id, Hz (u32), on a 25 fps clock |
| 6 sound track | id, on the current sequence |
| 7 clip | id, source kind (u8, 0 media or 1 sequence), source id, trim (i64 samples), trim Hz (u32), duration (i64 ticks), speed numerator (i32) and denominator (u32), gain dB and pan (f64 each) |
| 8 transition | last clip id, side (u8, 0 opens or 1 closes), before and after (i64 ticks each) |
| 9 speed key | at (i64 ticks), speed (i32 thousandths), straight (u8), for the next clip |
| 10 gap | i64 ticks |
| 11 finish, 12 abort | empty |
| 13 play | first output frame, frames (u32) |
| 14 seek | output frame |
| 15 command | UTF-8 desk or master handle line |
| 16 measure | first output frame and length in frames |
| 17 continue | job id and step from the previous answer |
| 18 audio stop | empty |
| 19 cancel measurement | job id |

Send source parts contiguously from offset zero. Hash the rate, channels,
frames and planar sample bits exactly as encoded, omitting ids and framing.
For a revision feed ContentHasher the root id, canonical timeline JSON as a
string and each sound media id and source hash in media order. Finish returns
the revision hash, sequence and output Hz as u32 and channels as u8. An ended
job adds its id and MeasurementReplaced. Abort, stop and cancel return
aborted, stopped and cancelled. Other staging acknowledgements are empty.
Seek returns the position. Command returns the desk hash and first unmixed
sequence frame.

Play and measurement share nine u64 fields. They give output start and length,
sequence start quotient and remainder, sequence end quotient and remainder
(denominator is output Hz), charge, work and unspent. Then come the revision
and desk hashes, a u32 byte length and runs of sequence start and desk hash.
Play adds one f32 sample peak per channel, a momentary presence byte and f64
LUFS (zero if absent), then planar f32 samples. In a browser those planes go
to the worklet. The worker returns the play report after the processor has
queued the matching generation, request and frame count. This receipt works
while suspended and releases no credit. A measurement instead adds job
id, completed step, next output frame and remaining frames. At zero remaining
it adds a presence byte and f64 integrated LUFS (zero if absent). Each token
works once. The player retains the exact filter and loudness state.

In the built page import audioPage from ./pkg/audio-page.js. Give it an AudioContext
and a status callback. Await request(opcode, payload, openId) for each staging
record, using Uint8Array and a BigInt id. To supply a document instead of edits,
declare zero edits and give open the document bytes as a fourth argument.
Use play(from, frames), command(line), seek(at), measure(from, frames),
resume(job, step), cancel(job) and stop(). The adapter reports rate, position,
queued frames, refill requests, held silence, underflow and errors. Request
another consecutive block on refill while playback is wanted. Stop releases
the endpoint. The page owns its context. The gate's tools/audio-output.js
drives a complete open through this interface.
