//! **pgm-rag-internal** = PGM_Rag_Internal (PsyGraphMediaRetrievalInternal): looking things up in a team's own
//! knowledge (VibeRoller T-398), without a language model and without any network: notes of an Obsidian-style vault,
//! team notes, knowledge entries.
//! - [`text`]: words, filler words, the Porter stemmer, trigrams
//! - [`note`]: a document from a markdown note (front-matter title / aliases / tags / type / project / links,
//!   headings, `[[wiki links]]`, #tags), or built by hand
//! - [`lsa`]: latent semantic analysis (a truncated randomized SVD of the TF-IDF matrix): meaning learned from the notes
//! - [`index`]: the lookup: BM25F over the fields, typo matching, LSA, score fusion with priors and title hits, a one-hop lift through
//!   the link graph, the project favoured, a relevance floor, MMR diversity, snippets within a budget
//! - [`vault`]: a folder of notes as documents, and its fingerprint (rebuild an index only when a note changed)
//!
//! Pure Rust, no dependencies; deterministic (the same notes and query give the same answer).

pub mod index;
pub mod lsa;
pub mod note;
pub mod text;
pub mod vault;

pub use index::{Hit, Index, Options};
pub use note::Doc;
