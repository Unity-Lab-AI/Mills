//! **pgm-dist-internal** = PGM_Dist_Internal (PsyGraphMediaDistributionInternal): shipping programs.
//! - [`releases`]: pre-built programs in `dist/<target>/`, described in manifests signed with Ed25519 (and, for a
//!   host, HMAC with its own secret), their files handed out
//! - [`update`]: a program updating itself: verify a signed manifest, swap its own binary in (the old one kept), a
//!   self-test of the new one, roll back
//! - [`zip`]: a small zip writer for download packages
//! - [`datamove`]: a program's data moved to another machine as one .tar.gz (pack, check: data only, unpack, group
//!   rights), the same on Windows and Linux without a tar program
//! - [`version`]: what a checkout runs (version + commit) and a build name read once at start
//! - [`setup`]: PGM Setup's logic: installing, updating and uninstalling the team's products per system, the stamp a
//!   hub appends to the setup program, the hub's install routes and device sign-in

pub mod datamove;
pub mod releases;
pub mod setup;
pub mod update;
pub mod version;
pub mod zip;
