# rocketfactory

The compute layer: everything heavy that is not drawing and not orchestration. Image engines (tiled, colour-managed
raster, brushes, filters), vector and text, media (decode, encode, playback, audio), 3D, and file formats, built so
that an editor of Photoshop, Premiere or Illustrator class can be put together from them.

It sits beside two other projects and knows neither:

- **moonglass** is the visual layer: everything seen and touched. It shows what rocketfactory computes, through thin
  adapters (viewports, workers, GPU presentation).
- **Mythwright** is the orchestration: projects, agents, pipelines and devices. It runs rocketfactory's work as jobs,
  for example renders spread over linked devices, and offers its commands to people and agents.

Every engine runs headless as well as in an app: natively (the desktop window, servers, command lines) and in the
browser (WebAssembly), from one source.

The name is a working name (the owner, 2026-12-13: "name may change in the future").

## Status

Nothing is built. The language is chosen by trials, not taste: see [docs/decisions](docs/decisions/README.md) 0002.
Ideas are taken from the owner's earlier project Argo (read only, as contracts, without its history).
