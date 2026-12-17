//! PGM_Storyboard_Internal: a shared thinking surface over a folder of files, for people and AI (board T-461,
//! phase 1; spec plans/storyboard-and-company.md, contract plans/storyboard-contract.md).
//!
//! One library, several front ends (the VibeRoller hub's `/api/storyboard/*`, `jcodepgm storyboard serve`, the Jcode
//! PGM plugin's tools, the web UI through the same command JSON):
//! - [`model`]: the document (the T-205 editor core's format, extended), the kinds table, canonical JSON and the etag;
//! - [`ops`]: the commands (add, move, place, resize, delete, connect, disconnect, group, ungroup, setProp, align,
//!   paste, setLinkProp, reorder, setGhost, attach, accept, reject), a patch applied all or nothing, proposals;
//! - [`file`]: `.storyboard/<name>.board.json` in a stable, diffable layout; the folder's files behind a safe path;
//!   a change watch;
//! - [`layout`]: where a new item goes (a breakdown's children, "near" an item, free spots), fit bounds;
//! - [`outline`]: the board as readable text with ids, and search;
//! - [`export`]: flow links to a Hyper Workflow document, a frame or outline to markdown;
//! - [`ask`]: the prompt for a model and the tolerant parser of its answer;
//! - [`presence`]: who is on a board and what they have selected (in the serving process; the watch wakes on it);
//! - [`service`]: every route of the contract behind one `handle(method, path, query, body, who)`;
//! - [`tools`]: the tool set (specs + dispatcher) the hub's Work tools and Jcode PGM's plugin both wrap.
//!
//! Snapping is the UI's: a command arrives with its final coordinates. Ids are `<kind prefix><seq>` (`c1` a card,
//! `l2` a link) from one counter, as the editor core makes them. Unknown fields are kept everywhere. Every refusal
//! is a plain sentence meant for a person.
pub mod ask;
pub mod export;
pub mod file;
pub mod layout;
pub mod model;
pub mod ops;
pub mod outline;
pub mod presence;
pub mod service;
pub mod tools;

pub use model::{canon, etag, normalize, Doc, Item, Link, Problem};
pub use ops::{accept, apply, apply_by, propose, reject, Stamp};
pub use service::{Reply, Service};
pub use tools::{call_tool, tool_specs, ToolSpec};

/// The document schema this library writes (the editor core's `schema: 1`).
pub const SCHEMA: u32 = 1;
