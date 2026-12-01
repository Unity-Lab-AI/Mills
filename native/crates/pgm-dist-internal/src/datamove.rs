//! Moving a program's DATA to another machine as one `.tar.gz`, exactly as it is (nothing reset, no code): what a
//! pack script (`tar -czf … --exclude`) and a restore script (`tar -tzf | grep -v` to refuse, `tar -xzf`, `chmod`) did,
//! the same on Windows and Linux and without a `tar` program.
//!
//! - [`DataSet`]: the paths that are data (files and folders, relative to the program's folder, `/`-separated) and the
//!   file name endings that are never packed (temporary files, logs)
//! - [`pack`]: the paths that exist, into a gzipped tar any `tar` reads (and an older restore script takes)
//! - [`list`] + [`foreign`]: what an archive holds, and every entry that is not data (another path, `..`, an absolute
//!   path, a link, a device): an archive with even one is refused whole
//! - [`unpack`]: checks first and writes nothing when it refuses; then unpacks into the folder; on Unix nothing new is
//!   readable by others (the restore script's `umask 0007`)
//! - [`share_with_group`] (Unix): `chmod -R u+rwX,g+rwX,o-rwx`, for data a group of accounts shares
//!
//! The reader takes what `tar` programs write: ustar, GNU long names, pax headers (bsdtar on Windows), and archives
//! written by other tools with `./` in front or `\` between folders.
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use std::fs::File;
use std::path::{Path, PathBuf};

/// What is data.
#[derive(Clone, Debug)]
pub struct DataSet {
    /// files and folders relative to the program's folder, `/`-separated (e.g. `bridge/auth.json`, `Chat`)
    pub paths: Vec<String>,
    /// file name endings never packed (e.g. `.tmp`, `.log`)
    pub skip_endings: Vec<String>,
}
impl DataSet {
    pub fn new(paths: &[&str], skip_endings: &[&str]) -> DataSet { DataSet { paths: paths.iter().map(|s| s.to_string()).collect(), skip_endings: skip_endings.iter().map(|s| s.to_string()).collect() } }
    /// Is this (clean, `/`-separated) entry name inside the data? A folder that only holds data paths (`bridge` for
    /// `bridge/auth.json`) counts too, as a folder.
    pub fn holds(&self, name: &str, is_dir: bool) -> bool {
        self.paths.iter().any(|p| name == p || name.starts_with(&format!("{p}/")) || (is_dir && p.starts_with(&format!("{name}/"))))
    }
    fn skipped(&self, file_name: &str) -> bool { self.skip_endings.iter().any(|e| file_name.ends_with(e.as_str())) }
}

/// What [`pack`] did.
#[derive(Debug, Default)]
pub struct Packed {
    /// the data paths found (in the set's order)
    pub paths: Vec<String>,
    /// how many files went in
    pub files: usize,
    /// symbolic links met and left out (a link is never data: it could point anywhere)
    pub links_left_out: Vec<String>,
}

/// The data paths that exist under `root`, in the set's order.
pub fn present(root: &Path, set: &DataSet) -> Vec<String> { set.paths.iter().filter(|p| std::fs::symlink_metadata(root.join(p)).is_ok()).cloned().collect() }

/// Packs the data under `root` into `out` (a gzipped tar). Err when there is nothing to pack or a file cannot be read;
/// a half-written `out` is removed.
pub fn pack(root: &Path, set: &DataSet, out: &Path) -> Result<Packed, String> {
    let paths = present(root, set);
    if paths.is_empty() { return Err(format!("Nothing to pack: none of the data paths is in {}.", root.display())); }
    let result = (|| -> Result<Packed, String> {
        let f = File::create(out).map_err(|e| format!("cannot write {}: {e}", out.display()))?;
        let mut tar = tar::Builder::new(GzEncoder::new(f, flate2::Compression::default()));
        tar.follow_symlinks(false);
        let mut done = Packed { paths: paths.clone(), ..Default::default() };
        for p in &paths { add(&mut tar, root, p, set, &mut done)?; }
        let gz = tar.into_inner().map_err(|e| format!("cannot finish the archive: {e}"))?;
        gz.finish().map_err(|e| format!("cannot finish the archive: {e}"))?;
        Ok(done)
    })();
    if result.is_err() { let _ = std::fs::remove_file(out); }
    result
}
fn add(tar: &mut tar::Builder<GzEncoder<File>>, root: &Path, rel: &str, set: &DataSet, done: &mut Packed) -> Result<(), String> {
    let abs = root.join(rel);
    let md = std::fs::symlink_metadata(&abs).map_err(|e| format!("{rel}: {e}"))?;
    let name = rel.rsplit('/').next().unwrap_or(rel);
    if md.file_type().is_symlink() { done.links_left_out.push(rel.to_string()); return Ok(()); }
    if md.is_dir() {
        tar.append_dir(format!("{rel}/"), &abs).map_err(|e| format!("{rel}: {e}"))?;
        let mut kids: Vec<String> = std::fs::read_dir(&abs).map_err(|e| format!("{rel}: {e}"))?.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect();
        kids.sort();
        for k in kids { add(tar, root, &format!("{rel}/{k}"), set, done)?; }
        return Ok(());
    }
    if set.skipped(name) || !md.is_file() { return Ok(()); }
    tar.append_path_with_name(&abs, rel).map_err(|e| format!("{rel}: {e}"))?;
    done.files += 1;
    Ok(())
}

/// One entry of an archive: its cleaned name (None when the name is not a safe relative path) and what it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry { pub raw: String, pub name: Option<String>, pub kind: Kind }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind { File, Dir, Link, Other }

/// A safe relative `/`-separated name: `\` read as `/`, `./` dropped, no `..`, not absolute, not empty.
pub fn clean(raw: &str) -> Option<String> {
    let s = raw.replace('\\', "/");
    if s.starts_with('/') || s.as_bytes().get(1) == Some(&b':') { return None; }
    let parts: Vec<&str> = s.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    if parts.is_empty() || parts.iter().any(|p| *p == "..") { return None; }
    Some(parts.join("/"))
}

fn open(archive: &Path) -> Result<tar::Archive<GzDecoder<File>>, String> {
    Ok(tar::Archive::new(GzDecoder::new(File::open(archive).map_err(|e| format!("cannot read {}: {e}", archive.display()))?)))
}
fn kind_of(h: &tar::Header, raw: &str) -> Option<Kind> {
    let t = h.entry_type();
    if t.is_pax_global_extensions() || t.is_pax_local_extensions() || t.is_gnu_longname() || t.is_gnu_longlink() { return None; }
    Some(if t.is_dir() || ((t.is_file()) && raw.ends_with('/') && h.as_ustar().is_none()) { Kind::Dir }
         else if t.is_file() || t.is_contiguous() { Kind::File }
         else if t.is_symlink() || t.is_hard_link() { Kind::Link }
         else { Kind::Other })
}

/// Every entry of a `.tar.gz` (Err when it is not one).
pub fn list(archive: &Path) -> Result<Vec<Entry>, String> {
    let mut a = open(archive)?;
    let mut out = vec![];
    for e in a.entries().map_err(|e| format!("{} is not a .tar.gz: {e}", archive.display()))? {
        let e = e.map_err(|e| format!("{} is not a readable .tar.gz: {e}", archive.display()))?;
        let raw = String::from_utf8_lossy(&e.path_bytes()).to_string();
        let Some(kind) = kind_of(e.header(), &raw) else { continue };
        out.push(Entry { name: clean(&raw), raw, kind });
    }
    Ok(out)
}

/// The entries that are not data, each with why (in words): outside the data paths, an unsafe name, a link, a device.
pub fn foreign(entries: &[Entry], set: &DataSet) -> Vec<String> {
    entries.iter().filter_map(|e| match (&e.name, e.kind) {
        (None, _) => Some(format!("{} (not a plain relative path)", e.raw)),
        (Some(_), Kind::Link) => Some(format!("{} (a link)", e.raw)),
        (Some(_), Kind::Other) => Some(format!("{} (not a file or a folder)", e.raw)),
        (Some(n), k) if !set.holds(n, k == Kind::Dir) => Some(e.raw.clone()),
        _ => None,
    }).collect()
}

/// Unpacks the archive into `dest` after checking every entry: Err (and nothing written) when an entry is not data or
/// when it holds no data at all. Returns how many files were written. On Unix nothing it writes is readable by others.
pub fn unpack(archive: &Path, dest: &Path, set: &DataSet) -> Result<usize, String> {
    let entries = list(archive)?;
    let bad = foreign(&entries, set);
    if !bad.is_empty() { return Err(format!("The archive holds more than the data ({}{}): refusing.", bad.iter().take(5).cloned().collect::<Vec<_>>().join(", "), if bad.len() > 5 { format!(" and {} more", bad.len() - 5) } else { String::new() })); }
    if !entries.iter().any(|e| e.kind == Kind::File) { return Err("The archive holds no data files: refusing.".into()); }
    let mut a = open(archive)?;
    a.set_preserve_permissions(true);
    a.set_preserve_mtime(true);
    let mut files = 0;
    for e in a.entries().map_err(|e| e.to_string())? {
        let mut e = e.map_err(|e| e.to_string())?;
        let raw = String::from_utf8_lossy(&e.path_bytes()).to_string();
        let Some(kind) = kind_of(e.header(), &raw) else { continue };
        let Some(name) = clean(&raw) else { return Err(format!("{raw}: not a plain relative path")) };
        let to: PathBuf = name.split('/').fold(dest.to_path_buf(), |p, c| p.join(c));
        if kind == Kind::Dir { std::fs::create_dir_all(&to).map_err(|x| format!("{name}: {x}"))?; no_others(&to); continue; }
        if let Some(parent) = to.parent() { std::fs::create_dir_all(parent).map_err(|x| format!("{name}: {x}"))?; }
        e.unpack(&to).map_err(|x| format!("{name}: {x}"))?;
        no_others(&to);
        files += 1;
    }
    Ok(files)
}

/// Unix: takes away every right of others (what `umask 0007` did for the restore script). Elsewhere nothing.
pub fn no_others(p: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(m) = std::fs::symlink_metadata(p) { if !m.file_type().is_symlink() { let mode = m.permissions().mode(); if mode & 0o007 != 0 { let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode & !0o007)); } } }
    }
    #[cfg(not(unix))]
    let _ = p;
}

/// Unix: `chmod -R u+rwX,g+rwX,o-rwx` (folders and files a group of accounts shares; links are left alone). Returns how
/// many entries it changed. Elsewhere it does nothing (0).
pub fn share_with_group(p: &Path) -> usize {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
        if m.file_type().is_symlink() { return 0; }
        let mode = m.permissions().mode() & 0o7777;
        let x = m.is_dir() || mode & 0o111 != 0;
        let want = (mode | 0o660 | if x { 0o110 } else { 0 }) & !0o007;
        let mut n = 0;
        if want != mode && std::fs::set_permissions(p, std::fs::Permissions::from_mode(want)).is_ok() { n += 1; }
        if m.is_dir() { if let Ok(rd) = std::fs::read_dir(p) { for e in rd.flatten() { n += share_with_group(&e.path()); } } }
        n
    }
    #[cfg(not(unix))]
    { let _ = p; 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scratch(tag: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("pgm-datamove-{tag}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }
    fn set() -> DataSet { DataSet::new(&["bridge/auth.json", "bridge/profiles", "Chat", "Rules"], &[".tmp", ".log"]) }
    fn put(root: &Path, rel: &str, text: &str) { let p = root.join(rel); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, text).unwrap(); }

    #[test]
    fn names_are_cleaned_and_unsafe_ones_refused() {
        assert_eq!(clean("./bridge/auth.json").as_deref(), Some("bridge/auth.json"));
        assert_eq!(clean("bridge\\profiles\\a\\auth.json").as_deref(), Some("bridge/profiles/a/auth.json"));
        assert_eq!(clean("Chat/"), Some("Chat".into()));
        for bad in ["../etc/passwd", "Chat/../../x", "/etc/passwd", "C:\\Windows\\x", "", "./"] { assert_eq!(clean(bad), None, "{bad}"); }
    }
    #[test]
    fn the_set_holds_its_paths_and_their_folders_only() {
        let s = set();
        assert!(s.holds("bridge/auth.json", false) && s.holds("bridge/profiles/a/auth.json", false) && s.holds("Rules", true) && s.holds("Rules/r.json", false));
        assert!(s.holds("bridge", true), "the folder a data file sits in");
        assert!(!s.holds("bridge", false) && !s.holds("bridge/server.js", false) && !s.holds("Chatty/x", false) && !s.holds("bridge/auth.json.bak", false) && !s.holds("web/index.html", false));
    }
    #[test]
    fn pack_then_unpack_gives_the_same_data_and_leaves_logs_out() {
        let src = scratch("src");
        put(&src, "bridge/auth.json", "{\"a\":1}"); put(&src, "bridge/profiles/x/auth.json", "{}"); put(&src, "Chat/agent-key.json", "k");
        put(&src, "Chat/deep/er/m.json", "m"); put(&src, "Chat/w.tmp", "t"); put(&src, "Rules/r.log", "l"); put(&src, "bridge/server.js", "code");
        std::fs::create_dir_all(src.join("Rules/empty")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc", src.join("Chat/link")).unwrap();
        let out = src.join("data.tar.gz");
        let p = pack(&src, &set(), &out).unwrap();
        assert_eq!(p.paths, vec!["bridge/auth.json", "bridge/profiles", "Chat", "Rules"]);
        assert_eq!(p.files, 4, "four data files; .tmp, .log and the code are not data");
        #[cfg(unix)]
        assert_eq!(p.links_left_out, vec!["Chat/link"]);
        let names: Vec<String> = list(&out).unwrap().into_iter().filter_map(|e| e.name).collect();
        assert!(names.contains(&"Rules/empty".into()) && !names.iter().any(|n| n.ends_with(".tmp") || n.ends_with(".log") || n.ends_with("server.js")), "{names:?}");
        let dst = scratch("dst");
        assert_eq!(unpack(&out, &dst, &set()).unwrap(), 4);
        assert_eq!(std::fs::read_to_string(dst.join("bridge/auth.json")).unwrap(), "{\"a\":1}");
        assert_eq!(std::fs::read_to_string(dst.join("Chat/deep/er/m.json")).unwrap(), "m");
        assert!(dst.join("Rules/empty").is_dir() && !dst.join("bridge/server.js").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &str| std::fs::metadata(dst.join(p)).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode("bridge/auth.json") & 0o007, 0, "nothing for others");
            std::fs::set_permissions(dst.join("Chat/agent-key.json"), std::fs::Permissions::from_mode(0o600)).unwrap();
            std::fs::set_permissions(dst.join("Chat/deep"), std::fs::Permissions::from_mode(0o700)).unwrap();
            assert!(share_with_group(&dst.join("Chat")) >= 2);
            assert_eq!(mode("Chat/agent-key.json") & 0o660, 0o660); assert_eq!(mode("Chat/deep") & 0o770, 0o770); assert_eq!(mode("Chat/deep") & 0o007, 0);
        }
        for d in [src, dst] { let _ = std::fs::remove_dir_all(d); }
    }
    #[test]
    fn an_archive_with_anything_but_data_is_refused_whole() {
        let src = scratch("bad");
        put(&src, "Chat/a.json", "a"); put(&src, "web/index.html", "<html>");
        let out = src.join("x.tar.gz");
        // written by hand: data first, then code
        { let f = File::create(&out).unwrap(); let mut t = tar::Builder::new(GzEncoder::new(f, flate2::Compression::default()));
          t.append_path_with_name(src.join("Chat/a.json"), "Chat/a.json").unwrap(); t.append_path_with_name(src.join("web/index.html"), "web/index.html").unwrap(); t.into_inner().unwrap().finish().unwrap(); }
        let dst = scratch("bad-dst");
        let e = unpack(&out, &dst, &set()).unwrap_err();
        assert!(e.contains("web/index.html") && e.contains("refusing"), "{e}");
        assert!(!dst.join("Chat").exists(), "nothing written, not even the data before it");
        // a link inside a data folder, and a name that climbs out
        let mut h = tar::Header::new_gnu(); h.set_entry_type(tar::EntryType::Symlink); h.set_size(0); h.set_mode(0o777);
        let out2 = src.join("y.tar.gz");
        { let f = File::create(&out2).unwrap(); let mut t = tar::Builder::new(GzEncoder::new(f, flate2::Compression::default()));
          t.append_link(&mut h, "Chat/evil", "/etc/passwd").unwrap(); t.into_inner().unwrap().finish().unwrap(); }
        assert!(unpack(&out2, &dst, &set()).unwrap_err().contains("(a link)"));
        let entries = vec![Entry { raw: "Chat/../../x".into(), name: clean("Chat/../../x"), kind: Kind::File }];
        assert_eq!(foreign(&entries, &set()), vec!["Chat/../../x (not a plain relative path)"]);
        // not a tar.gz at all, and an empty one
        std::fs::write(src.join("z.tar.gz"), "nope").unwrap();
        assert!(unpack(&src.join("z.tar.gz"), &dst, &set()).is_err());
        { let f = File::create(src.join("e.tar.gz")).unwrap(); tar::Builder::new(GzEncoder::new(f, flate2::Compression::default())).into_inner().unwrap().finish().unwrap(); }
        assert!(unpack(&src.join("e.tar.gz"), &dst, &set()).unwrap_err().contains("no data files"));
        for d in [src, dst] { let _ = std::fs::remove_dir_all(d); }
    }
    #[test]
    fn nothing_to_pack_is_said_and_leaves_no_file() {
        let src = scratch("empty");
        let out = src.join("o.tar.gz");
        assert!(pack(&src, &set(), &out).unwrap_err().starts_with("Nothing to pack"));
        assert!(!out.exists());
        let _ = std::fs::remove_dir_all(src);
    }
}
