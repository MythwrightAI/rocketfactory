# next: Read raster samples in bands and refuse a failed reservation

## Status

proposed

## Date

2026-12-21

## Context

Card rocketfactory-54 follows decision 0022. A valid file can fit its format limits while the input, decoded
channels and output tiles together exceed available memory. A limit on inflated PNG bytes also leaves the sum
of IDAT payloads unchecked.

## Decision

Charge the tiles for each rectangle once before writing its bands. Each band has at most 256 rows and at most
4 MiB of samples per stream, except that a wider row needs room for one whole row. Buffers can have spare
capacity. The reader writes pieces within single tiles so the raster stack can reserve new tile storage before
editing the map. A failed buffer reservation returns a sentence and the caller receives no partial stack.

- PNG borrows the checked IDAT payloads in order. Their combined size is held to PngLimits.compressed, by
  default 1 GiB independently of the inflated limit. This counts even unused bytes after the stream. The filter
  keeps the last unfiltered row across bands. Only the default image is read. PNG animation frames are not read.
- TIFF reads only the first image. Later pages are not read. Each strip starts a fresh stream. A raw strip of
  multiple rows with at least one extra byte per row gap is ambiguous and refused. Even a writer omitting
  padding on the last row can shift every row after the first.
- Inflate keeps the last 32 KiB of original bytes and updates Adler-32 before the consumer modifies a band.
  A distance can cross a band boundary but cannot reach an earlier strip.
- PSD reads raw samples and PackBits row counts in place. It expands only the current band of each colour and
  alpha channel, then the mask separately. A composite with no layers uses the same band reader.

## Alternatives that lost

A single reservation for the decoded image still holds the whole image alongside the last output tile.
Charging the tiles of each band separately can count the same tile many times, especially with short strips.

## Consequences

Peak resident memory in KiB on Linux, one fresh release process per read, including the input and output stack.
The same 4096 by 4096 files were read with default options at 799ac7f and in this lane. Each PSD has one
8-bit RGBA layer and a packed RGB composite. The 8-bit RGBA PNG uses stored blocks and 64 KiB IDAT chunks.

| File | Before | After |
| --- | ---: | ---: |
| Raw PSD | 267468 | 201224 |
| PackBits PSD | 202988 | 140888 |
| PNG | 266684 | 205148 |

The measurements are process high-water marks from GNU time, not guarantees for other inputs. The format and
stack limits still apply. Fallible reservations cover reader buffers. They cannot guarantee recovery from an OS
kill after overcommit or make every shared pointer and tree node in downstream engines fallible. Host isolation
under decision 0022 still applies.
