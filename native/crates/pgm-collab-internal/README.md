# pgm-collab-internal: PGM_Collab_Internal (PsyGraphMediaCollaborationInternal)

Working together, people and AI agents at the same time.

- `board::Board::new(dir)`: one JSON file, written atomically; tasks that are calendar entries too (`parse_due`,
  `next_due`, `day_key`), time-bounded claims, a revision per task, tombstones, an activity log; the agent tools
  (`tool_op`, `route_op`)
- `notes::Notes::new(dir)`: markdown notes in folders (real .md files), case-insensitive names, who saved each last
- `worktree::Worktrees::new(root, cfg)`: projects (a git repository each) and one worktree per person; `git(dir, args)`
- `forgejo::Mirror::new(root, cfg)`: people's Forgejo tokens and the board ↔ issues mirror
- `vault::Vault::new(dir, push)`: a git-backed vault (the PsyGraphMedia-Vault): `write` / `remove` / `mv` / `restore`
  a note as one commit by its `Author`, pushed before the checkout moves (a refused push changes nothing), an
  optimistic lock (`Base::Rev`, 409 with the current text), `history`, `version`, `pull`; `clean_path`, `secret_line`
- `docs`: the docs wiki's layout (team note plans/docs-wiki.md): `folder_for`, `pages`, `page_info` / `badges`,
  `backlinks`, generated blocks (`set_block`, `block_refusal`), `scaffold`, mirrored repo files (`mirror_changes`)

## Use it in another project

```rust
use pgm_collab_internal::{board::Board, notes::Notes};
let board = Board::new("data/Board".into());
let notes = Notes::new("data/Notes".into());
```
