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

No engine is built yet. The language was chosen by trials, not taste (decisions 0002 and 0003: Rust, with explicit
vectors; [results](docs/trials-results.md)). `rocketfactory-core` holds what every engine shares: the allowlist of
formats and their limits; values, `RationalTime`, `ContentHash` and requests; and the handle registry and its
manifest, which `rocketfactory handles` (the `cli` crate) writes out as TOML or, with `--json`, as JSON. With no
engine built in, the manifest has no handles yet.
Ideas are taken from the owner's earlier project Argo (read only, as contracts, without its history).
