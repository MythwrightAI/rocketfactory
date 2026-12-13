# rocketfactory

The compute layer: everything heavy that is not drawing and not orchestration. Image engines (tiled, colour-managed
raster, brushes, filters), vector and text, media (decode, encode, playback, audio), 3D, and file formats, built so
that professional image, video and vector editors can be put together from them.

It sits beside two other projects and knows neither:

- **moonglass** is the visual layer: everything seen and touched. It shows what rocketfactory computes, through thin
  adapters (viewports, workers, GPU presentation).
- **Mythwright** is the orchestration: projects, agents, pipelines and devices. It runs rocketfactory's work as jobs,
  for example renders spread over linked devices, and offers its commands to people and agents.

Every engine runs headless as well as in an app: natively (the desktop window, servers, command lines) and in the
browser (WebAssembly), from one source.

The name is a working name (the owner, 2026-12-13: "name may change in the future").

## Status

Nothing is built. The language is chosen by trials, not taste (decision 0002). The trials are done
([results](docs/trials-results.md)), and decision 0003 proposes Rust for the owner's word: see
[docs/decisions](docs/decisions/README.md).
Ideas are taken from the owner's earlier project Argo (read only, as contracts, without its history).
