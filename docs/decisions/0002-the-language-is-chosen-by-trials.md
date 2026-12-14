# 0002: The language is chosen by measured trials of Rust, Mojo and C++

## Status

superseded by [0003](0003-rust-with-explicit-vectors.md)

## Date

2026-12-13

## Context

The owner, 2026-12-13: "because this is our compute layer though part of me wonders if we should consider using
MOJO. I'm not super convinced but it does seem like it offers alot of conveniences for what we'd be trying to do. I
also don't want to necessarily rule out C++/C. I think I still lean in Rust's favor but it felt worth bringing up.
feels like we should consider doing experimental trials with each and see which one ends up being the msot favorable
via the data".

## Decision

The same small set of engine kernels is written in Rust, Mojo and C++ by agents under the same brief, and measured on
the same machines. The language that wins on the data becomes rocketfactory's, recorded in an entry that supersedes
this one. The trial's plan, kernels and measures are in [trials](../trials.md).

## Alternatives that lost

- **Choosing Rust now** (the owner's lean, and the rest of the stack's language): kept as the likely outcome, but the
  owner asked for data first.

## Consequences

- The toolchains for Mojo, WebAssembly in C++ (Emscripten) and Rust's WebAssembly target must be fetched; each needs
  the owner's word before it is.
