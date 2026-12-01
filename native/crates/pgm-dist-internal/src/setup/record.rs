//! What one install put where, kept as `<state dir>/<product>.json`: the files it wrote, the folders it made, the PATH
//! entry it added, the .deb it installed, the Uninstall entry. An uninstall removes exactly that, and an update removes
//! what the version before it had and the new one has not.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use super::{Env, Product};
use pgm_core_internal::Result;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub product: String,
    pub version: String,
    /// when (ms since 1970)
    #[serde(default)] pub at: u64,
    /// the hub it came from
    #[serde(default)] pub hub: String,
    /// every file it wrote (a menu entry and a shortcut too)
    #[serde(default)] pub files: Vec<PathBuf>,
    /// the folders it made (an uninstall removes them when they are empty)
    #[serde(default)] pub dirs: Vec<PathBuf>,
    /// the folder it put on the user PATH (Windows), only when it was not there before
    #[serde(default)] pub path_dir: Option<PathBuf>,
    /// the Debian package it installed with apt (Linux)
    #[serde(default)] pub deb: Option<String>,
    /// the folder `vr-host install` put the AI host in
    #[serde(default)] pub host_dir: Option<PathBuf>,
    /// the program to start (shown after the install, used by the shortcut)
    #[serde(default)] pub program: Option<PathBuf>,
    /// the Uninstall entry under HKCU (Windows)
    #[serde(default)] pub uninstall_entry: bool,
}
fn file(env: &Env, p: Product) -> PathBuf { env.state_dir().join(format!("{}.json", p.id())) }
impl Record {
    pub fn new(p: Product, version: &str) -> Record { Record { product: p.id().into(), version: version.into(), at: pgm_core_internal::now_ms(), ..Default::default() } }
    /// What PGM Setup installed of that product, if anything.
    pub fn load(env: &Env, p: Product) -> Option<Record> { serde_json::from_slice(&std::fs::read(file(env, p)).ok()?).ok() }
    pub fn save(&self, env: &Env) -> Result<()> {
        let p = Product::from_id(&self.product).ok_or_else(|| pgm_core_internal::Error::msg("unknown product"))?;
        std::fs::create_dir_all(env.state_dir())?;
        let f = file(env, p);
        let tmp = f.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, &f)?;
        Ok(())
    }
    pub fn remove(env: &Env, p: Product) { let _ = std::fs::remove_file(file(env, p)); }
    /// Every product PGM Setup has installed here.
    pub fn all(env: &Env) -> Vec<Record> { Product::ALL.into_iter().filter_map(|p| Record::load(env, p)).collect() }
    /// A folder it made (each one only once).
    pub fn made_dir(&mut self, d: &Path) { if !self.dirs.iter().any(|x| x == d) { self.dirs.push(d.to_path_buf()); } }
    pub fn wrote(&mut self, f: &Path) { if !self.files.iter().any(|x| x == f) { self.files.push(f.to_path_buf()); } }
}

/// Makes a folder and its missing parents, noting each one made in the record.
pub fn make_dirs(rec: &mut Record, dir: &Path) -> Result<()> {
    let mut missing = vec![];
    let mut d = Some(dir);
    while let Some(x) = d { if x.as_os_str().is_empty() || x.exists() { break; } missing.push(x.to_path_buf()); d = x.parent(); }
    std::fs::create_dir_all(dir)?;
    for m in missing.into_iter().rev() { rec.made_dir(&m); }
    Ok(())
}
