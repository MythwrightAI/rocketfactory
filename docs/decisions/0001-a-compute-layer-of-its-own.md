# 0001: The compute layer is a repository of its own, beside moonglass and Mythwright

## Status

accepted

## Date

2026-12-13

## Context

The owner set the goal on 2026-12-13: professional image, video and vector editors, built to the standard people expect of the best tools in each field. Editors of that kind
rest on heavy engines (a tiled, colour-managed image pipeline, a brush engine, vector and text, decode, encode and
playback). moonglass's decision 0008 keeps moonglass to GPU primitives, not an engine. The owner's word: "lets do
separate engines repo and call it rocketfactory. its our layer for everything compute related essentially (name may
change in the future)".

## Decision

- rocketfactory holds the engines, one crate or module per engine, each usable headless and from an app, natively and
  in the browser.
- moonglass shows them through thin adapters and depends on nothing here at its core; Mythwright runs their work as
  jobs and offers their commands; neither is depended on by rocketfactory.
- Engines describe their tools, parameters and commands as data, so templates and agents can put them together.
- Ideas are ported from Argo (read only, `~/argo-src`) as contracts, without history.

## Alternatives that lost

- **Inside moonglass.** Against moonglass's 0008, ties heavy compute to a UI kit's release pace, and could not run
  headless for exports and render jobs.
- **A repository per engine.** Engines share pixel, colour and buffer types; one workspace keeps them in step.

## Consequences

- A third toolchain and gate to keep; the discipline is Mythwright's (a gate that must pass, decisions, tests as
  sentences, size limits).
- Codec patents and licences stay here, away from moonglass.
