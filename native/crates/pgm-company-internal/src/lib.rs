//! PGM_Company_Internal: a Paperclip-style company of agents over a project folder (board T-461, phases 5 and 6; spec
//! plans/company.md). A company has agents (an org chart, one boss each, the CEO on top), goals and issues; agents run
//! in heartbeats the scheduler starts (a wake on an assignment, a comment, a timer, a routine or a decided approval),
//! check issues out atomically, comment, and file approvals the board (a person) decides. The scheduler is plain code;
//! the model only runs inside a heartbeat the host starts from the RunSpec this library hands out.
//!
//! Round 2 (5.96.0, an orchestrator you talk to): the root agent is the **orchestrator** ([`model::orchestrator`]; the
//! board talks only to it, in one persistent chat, `.company/chat.jsonl`); a person's message wakes it (`chat`), it
//! replies with `company_chat`, and a chat-woken run that never replied leaves its final text in the chat. Agents are
//! **specialists** (`capabilities`, `skills`, shown in every prompt's roster) that cooperate: **questions**
//! (`.company/questions/q<n>.json`) go to the asker's boss by default, to a peer by name, or to the board directly only
//! with a reason (capped per day); a recipient may escalate one up the chain (the orchestrator to the board), and the
//! answer flows back down waking each asker. Issues gain a **reviewer** (an agent is woken with `review_requested` and
//! may approve or request changes) and versioned **documents** (`plan`, `notes`, `result`). `GET inbox` is the board's
//! inbox. New wake reasons: `chat`, `question`, `answered`, `review_requested`, `changes_requested`.
//!
//! One library, several front ends (the VibeRoller hub's `/api/company/*`, `jcodepgm company`, the Jcode PGM plugin's
//! tools, the hub's Work tools):
//! - [`model`]: the statuses, the status transition rules, the id makers, the agent name check, `who` (a person or
//!   `agent:<name>`) and what each may do;
//! - [`store`]: the files under `<root>/.company/` (JSON values, unknown fields kept, atomic writes, the counters, the
//!   append-only activity and cost journals, the local run records, wake queue and warning marks);
//! - [`service`]: every route of the spec behind one `handle(method, path, query, body, who)`, and the calls a host
//!   makes directly (`tick`, `run_started`, `run_line`, `run_finished`);
//! - [`conversation`]: round 2's routes behind the same `handle`: the chat, the questions (ask, answer, escalate,
//!   withdraw, the chain), the inbox and an issue's documents;
//! - [`scheduler`]: one tick (wakes coalesced per agent, timers, routines, budgets, the strategy gate) and what a run
//!   leaves behind (the session, the usage, the cost event, released checkouts, follow-up wakes);
//! - [`budget`]: a scope's state from its limit and its month's spend, the month totals, warn once;
//! - [`prompt`]: the heartbeat prompt (identity, the wake, the issues with their ancestry, the contract, the tools), the
//!   orchestrator's prompt (the chat, the roster, the questions to it) and a specialist's additions;
//! - [`tools`]: the eighteen `company_*` tools (specs + dispatcher) the plugin and the Work tools both wrap;
//! - [`board`]: the storyboard `company` (a frame per goal, a card per issue, `splits` and `depends` links);
//! - [`package`]: export without secrets and import into an empty folder.
//!
//! Every refusal is a plain sentence meant for a person (`{ error }`); 404 when there is no company, 409 for a checkout
//! someone else holds, 403 for an agent doing a person's thing, 400 for bad input.
pub mod board;
pub mod budget;
pub mod conversation;
pub mod model;
pub mod package;
pub mod prompt;
pub mod scheduler;
pub mod service;
pub mod store;
pub mod tools;

pub use service::{Reply, Service};
pub use store::Store;
pub use tools::{call_tool, tool_specs, ToolSpec};

/// The company file schema this library writes (`company.json`'s `schema: 1`).
pub const SCHEMA: u32 = 1;
