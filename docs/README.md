---
type: doc
kind: page
title: "VibeRoller - docs - README"
project: VibeRoller
status: draft
source: [docs/]
commit: a5dc002
owner: sponge
tags: [type/doc, project/viberoller, kind/page]
---

# VibeRoller docs

These pages describe how the VibeRoller hub is built and run. Each statement cites the repo paths it was read from.
The `docs/` folder is mirrored into VibeRoller's wiki in the vault (`Projects/VibeRoller/docs/Repo/`), so edit these
files in the repository, not in the wiki (`pgm_collab_internal::docs::mirrors` in
`native/crates/pgm-collab-internal/src/docs.rs`).

## Architecture

- [[VibeRoller - docs - architecture]]: the parts, how a request is answered, the fallback chain, live and dev.
- [[VibeRoller - docs - hub-modules]]: the Rust hub's modules and the PGM libraries they use.
- [[VibeRoller - docs - js-fallback-hub]]: the JavaScript hub, when it serves, and what still works on it.
- [[VibeRoller - docs - ai-host-protocol]]: how an AI host links to the hub over `/node/*`.
- [[VibeRoller - docs - data-files]]: the data files, who reads them, and the add-only rule.

## Operations

- [[VibeRoller - docs - deploy]]: deploy, the auto-deploy, builds and rollback, the dev hub.
- [[VibeRoller - docs - runbooks]]: a deploy that rolls back, a host that won't connect, a stale worktree, going live.

## Elsewhere

- [[VibeRoller - README]], [[VibeRoller - LAWS]], [[VibeRoller - deploy - README]], [[VibeRoller - native - README]]
- The libraries: [[pgm-libs - docs - README]]
