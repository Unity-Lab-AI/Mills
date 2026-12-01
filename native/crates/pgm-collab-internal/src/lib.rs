//! **pgm-collab-internal** = PGM_Collab_Internal (PsyGraphMediaCollaborationInternal): working together.
//! - [`board`]: a task board people and AI agents work at the same time: tasks that are calendar entries too,
//!   time-bounded claims, a revision per task, tombstones, an activity log, month-end aware repeats; the agent tools;
//!   one JSON file, written atomically
//! - [`notes`]: markdown notes in folders (real .md files), case-insensitive names, who saved each last; the agent tools
//! - [`worktree`]: projects (a git repository each) and one worktree per person, made on first use
//! - [`forgejo`]: a Forgejo instance: people's tokens, the board ↔ issues mirror
//! - [`vault`]: a git-backed vault's notes written, moved, deleted and restored as one commit each by their author,
//!   pushed first; history, an optimistic lock, a background pull, no secrets (T-428)
//! - [`docs`]: the docs wiki's layout in a vault: per-project wikis, page front-matter and badges, generated blocks,
//!   the scaffold a new project gets, mirrored repo files (T-423)
//! - [`autodoc`]: the auto-documentation: a project's code at a commit made into Reference pages and a gap list in its
//!   wiki, incremental by changed files, the same bytes for the same code (T-424)

pub mod autodoc;
pub mod codefind;
pub mod board;
pub mod docs;
pub mod vault;
pub mod forgejo;
pub mod notes;
pub mod rules;
pub mod worktree;
