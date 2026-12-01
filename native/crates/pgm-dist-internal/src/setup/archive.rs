//! Reading the packages the team ships: .zip (stored or deflated, the way pgm-dist-internal's own zip writer and most
//! tools write them) and .tar.gz (ustar, GNU long names, pax paths). Nothing is written here: the entries come back as
//! data, each path checked first (no absolute path, no `..`, no link that leads outside), so a bad package cannot put a
//! file anywhere but where it is unpacked.
use pgm_core_internal::{Error, Result};
use std::io::Read;

/// At most this much unpacked (a guard against a zip bomb).
const MAX_TOTAL: u64 = 4 << 30;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind { File { data: Vec<u8>, exec: bool }, Dir, Link(String) }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item { pub path: String, pub kind: Kind }

/// A path inside a package, made plain ('/' separated, no "./"), or None when it would leave the folder.
pub fn clean(p: &str) -> Option<String> {
    let p = p.replace('\\', "/");
    if p.starts_with('/') || p.contains(':') { return None; }
    let parts: Vec<&str> = p.split('/').filter(|s| !s.is_empty() && *s != ".").collect();
    if parts.is_empty() || parts.iter().any(|s| *s == ".." || s.chars().any(|c| c.is_control())) { return None; }
    Some(parts.join("/"))
}
/// A link's target stays inside the package.
fn link_ok(path: &str, target: &str) -> bool {
    if target.starts_with('/') || target.contains(':') || target.contains('\\') { return false; }
    let mut depth: i64 = path.matches('/').count() as i64;
    for s in target.split('/') { match s { "" | "." => {} ".." => { depth -= 1; if depth < 0 { return false; } } _ => depth += 1 } }
    true
}
fn push(out: &mut Vec<Item>, path: &str, kind: Kind) -> Result<()> {
    let Some(p) = clean(path) else { return Err(Error::msg(format!("the package has a file outside its folder ({path}): not installed"))) };
    if let Kind::Link(t) = &kind { if !link_ok(&p, t) { return Err(Error::msg(format!("the package has a link leading outside its folder ({p}): not installed"))); } }
    out.push(Item { path: p, kind });
    Ok(())
}
fn total(items: &[Item]) -> u64 { items.iter().map(|i| match &i.kind { Kind::File { data, .. } => data.len() as u64, _ => 0 }).sum() }

/// A .zip's entries.
pub fn unzip(z: &[u8]) -> Result<Vec<Item>> {
    let bad = || Error::msg("the .zip is damaged");
    let u16_at = |o: usize| -> Result<u16> { z.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or_else(bad) };
    let u32_at = |o: usize| -> Result<u32> { z.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(bad) };
    // the end of central directory record, in the last 64 KB
    let from = z.len().saturating_sub(65_557);
    let eocd = (from..z.len().saturating_sub(21)).rev().find(|&i| z[i..i + 4] == [0x50, 0x4b, 0x05, 0x06]).ok_or_else(bad)?;
    let count = u16_at(eocd + 10)? as usize;
    let mut at = u32_at(eocd + 16)? as usize;
    if count == 0xffff || at == 0xffff_ffff { return Err(Error::msg("the .zip is a ZIP64 one, which this setup does not read")); }
    let mut out = vec![];
    for _ in 0..count {
        if u32_at(at)? != 0x0201_4b50 { return Err(bad()); }
        let method = u16_at(at + 10)?;
        let crc = u32_at(at + 16)?;
        let (csize, usize_) = (u32_at(at + 20)? as usize, u32_at(at + 24)? as u64);
        let (nlen, xlen, clen) = (u16_at(at + 28)? as usize, u16_at(at + 30)? as usize, u16_at(at + 32)? as usize);
        let attrs = u32_at(at + 38)?;
        let local = u32_at(at + 42)? as usize;
        let name = String::from_utf8_lossy(z.get(at + 46..at + 46 + nlen).ok_or_else(bad)?).to_string();
        at += 46 + nlen + xlen + clen;
        let mode = attrs >> 16;
        if name.ends_with('/') { if clean(&name).is_some() { push(&mut out, &name, Kind::Dir)?; } continue; }
        if u32_at(local)? != 0x0403_4b50 { return Err(bad()); }
        let start = local + 30 + u16_at(local + 26)? as usize + u16_at(local + 28)? as usize;
        let raw = z.get(start..start + csize).ok_or_else(bad)?;
        if usize_ + total(&out) > MAX_TOTAL { return Err(Error::msg("the .zip unpacks to more than 4 GB: not installed")); }
        let data = match method {
            0 => raw.to_vec(),
            8 => { let mut d = Vec::with_capacity(usize_ as usize); flate2::read::DeflateDecoder::new(raw).take(usize_ + 1).read_to_end(&mut d).map_err(|_| bad())?; d }
            m => return Err(Error::msg(format!("the .zip uses a compression this setup does not read ({m})"))),
        };
        if data.len() as u64 != usize_ || crate::zip::crc32(&data) != crc { return Err(Error::msg(format!("{name} in the .zip is damaged (its checksum does not match)"))); }
        if mode & 0o170000 == 0o120000 { push(&mut out, &name, Kind::Link(String::from_utf8_lossy(&data).to_string()))?; continue; }
        // an entry with no Unix mode (made on Windows): a program by its name
        let exec = if mode != 0 { mode & 0o111 != 0 } else { name.ends_with(".exe") };
        push(&mut out, &name, Kind::File { data, exec })?;
    }
    Ok(out)
}

/// A .tar.gz's entries.
pub fn untar_gz(gz: &[u8]) -> Result<Vec<Item>> {
    let mut tar = vec![];
    flate2::read::MultiGzDecoder::new(gz).take(MAX_TOTAL + 1).read_to_end(&mut tar).map_err(|_| Error::msg("the .tar.gz is damaged"))?;
    if tar.len() as u64 > MAX_TOTAL { return Err(Error::msg("the .tar.gz unpacks to more than 4 GB: not installed")); }
    untar(&tar)
}
fn octal(f: &[u8]) -> u64 {
    if f.first().map(|b| b & 0x80 != 0).unwrap_or(false) { return f[1..].iter().fold(0u64, |a, b| (a << 8) | *b as u64); } // base-256
    let s = String::from_utf8_lossy(f); u64::from_str_radix(s.trim_matches(|c: char| c == '\0' || c == ' '), 8).unwrap_or(0)
}
fn cstr(f: &[u8]) -> String { String::from_utf8_lossy(f.split(|b| *b == 0).next().unwrap_or(&[])).to_string() }
/// pax "<len> key=value\n" records: (path, linkpath)
fn pax(d: &[u8]) -> (Option<String>, Option<String>) {
    let (mut p, mut l) = (None, None);
    let s = String::from_utf8_lossy(d);
    for rec in s.split('\n') { if let Some((_, kv)) = rec.split_once(' ') { if let Some(v) = kv.strip_prefix("path=") { p = Some(v.to_string()); } if let Some(v) = kv.strip_prefix("linkpath=") { l = Some(v.to_string()); } } }
    (p, l)
}
pub fn untar(t: &[u8]) -> Result<Vec<Item>> {
    let bad = || Error::msg("the .tar is damaged");
    let (mut out, mut at) = (vec![], 0usize);
    let (mut long_name, mut long_link): (Option<String>, Option<String>) = (None, None);
    while at + 512 <= t.len() {
        let h = &t[at..at + 512];
        if h.iter().all(|b| *b == 0) { break; }
        let size = octal(&h[124..136]) as usize;
        let data = t.get(at + 512..at + 512 + size).ok_or_else(bad)?;
        at += 512 + size.div_ceil(512) * 512;
        let ty = h[156];
        let mut name = cstr(&h[0..100]);
        if &h[257..262] == b"ustar" { let prefix = cstr(&h[345..500]); if !prefix.is_empty() { name = format!("{prefix}/{name}"); } }
        match ty {
            b'L' => { long_name = Some(cstr(data)); continue; }
            b'K' => { long_link = Some(cstr(data)); continue; }
            b'x' => { let (p, l) = pax(data); if p.is_some() { long_name = p; } if l.is_some() { long_link = l; } continue; }
            b'g' => continue,
            _ => {}
        }
        let name = long_name.take().unwrap_or(name);
        let link = long_link.take().unwrap_or_else(|| cstr(&h[157..257]));
        let mode = octal(&h[100..108]) as u32;
        match ty {
            b'0' | 0 | b'7' => push(&mut out, &name, Kind::File { data: data.to_vec(), exec: mode & 0o111 != 0 })?,
            b'5' => { if clean(&name).is_some() { push(&mut out, &name, Kind::Dir)?; } }
            b'2' => push(&mut out, &name, Kind::Link(link))?,
            // a hard link: a copy of the file it names
            b'1' => {
                let target = clean(&link).ok_or_else(|| Error::msg("the .tar has a hard link outside its folder: not installed"))?;
                let kind = out.iter().rev().find(|i| i.path == target).map(|i| i.kind.clone()).ok_or_else(bad)?;
                push(&mut out, &name, kind)?;
            }
            _ => {} // devices, fifos: never in a program's package
        }
        if total(&out) > MAX_TOTAL { return Err(Error::msg("the .tar unpacks to more than 4 GB: not installed")); }
    }
    Ok(out)
}
/// The entries of a package by its file name (.zip, .tar.gz / .tgz).
pub fn read(name: &str, bytes: &[u8]) -> Result<Vec<Item>> {
    let n = name.to_ascii_lowercase();
    if n.ends_with(".zip") { unzip(bytes) } else if n.ends_with(".tar.gz") || n.ends_with(".tgz") { untar_gz(bytes) } else { Err(Error::msg(format!("{name} is not a package this setup can unpack"))) }
}
/// The one top folder every entry is in, taken away (as `tar` users expect: the package's own folder becomes the install
/// folder); entries as they are when there is no single top folder.
pub fn without_top(items: Vec<Item>) -> Vec<Item> {
    let top = |p: &str| p.split('/').next().unwrap_or("").to_string();
    let Some(first) = items.first().map(|i| top(&i.path)) else { return items };
    let all_in = items.iter().all(|i| top(&i.path) == first && (i.path.contains('/') || i.kind == Kind::Dir));
    if !all_in { return items; }
    items.into_iter().filter_map(|i| i.path.split_once('/').map(|(_, rest)| Item { path: rest.to_string(), kind: i.kind })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zip::{zip, Entry};
    fn tar_entry(name: &str, ty: u8, mode: u32, data: &[u8], link: &str) -> Vec<u8> {
        let mut h = vec![0u8; 512];
        h[..name.len()].copy_from_slice(name.as_bytes());
        h[100..107].copy_from_slice(format!("{mode:07o}").as_bytes());
        h[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
        h[156] = ty; h[157..157 + link.len()].copy_from_slice(link.as_bytes());
        h[257..263].copy_from_slice(b"ustar\0");
        let mut out = h; out.extend_from_slice(data); out.resize(out.len().div_ceil(512) * 512, 0); out
    }
    #[test]
    fn a_zip_comes_back_as_it_went_in() {
        let z = zip(&[Entry { name: "App/run".into(), data: b"#!/bin/sh\n".to_vec(), exec: true, binary: false }, crate::zip::e("App/README.txt".into(), "hello ".repeat(50))]);
        let items = unzip(&z).unwrap();
        assert_eq!(items[0], Item { path: "App/run".into(), kind: Kind::File { data: b"#!/bin/sh\n".to_vec(), exec: true } });
        assert_eq!(items[1].path, "App/README.txt");
        let flat = without_top(items);
        assert_eq!(flat.iter().map(|i| i.path.as_str()).collect::<Vec<_>>(), ["run", "README.txt"]);
        let mut broken = z.clone(); broken[30 + "App/run".len() + 1] ^= 0xff; // a byte of the first file
        assert!(unzip(&broken).is_err(), "a damaged zip is refused");
    }
    #[test]
    fn a_tar_gz_with_long_names_links_and_folders() {
        let long = format!("pkg/{}/bin", "d".repeat(120));
        let mut t = vec![];
        t.extend(tar_entry("pkg/", b'5', 0o755, b"", ""));
        t.extend(tar_entry("pkg/app", b'0', 0o755, b"ELF", ""));
        t.extend(tar_entry("././@LongLink", b'L', 0, format!("{long}\0").as_bytes(), ""));
        t.extend(tar_entry("pkg/ddd", b'0', 0o644, b"long one", ""));
        t.extend(tar_entry("pkg/lib.so", b'2', 0o777, b"", "app"));
        t.extend(vec![0u8; 1024]);
        let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast()); std::io::Write::write_all(&mut gz, &t).unwrap();
        let items = without_top(untar_gz(&gz.finish().unwrap()).unwrap());
        assert_eq!(items.iter().map(|i| i.path.clone()).collect::<Vec<_>>(), vec!["app".to_string(), long.trim_start_matches("pkg/").to_string(), "lib.so".into()]);
        assert_eq!(items[0].kind, Kind::File { data: b"ELF".to_vec(), exec: true });
        assert_eq!(items[2].kind, Kind::Link("app".into()));
    }
    #[test]
    fn nothing_may_leave_its_folder() {
        for p in ["/etc/passwd", "../x", "a/../../x", "C:/Windows/x", "a\\..\\..\\x"] { assert_eq!(clean(p), None, "{p}"); }
        assert_eq!(clean("./a//b/"), Some("a/b".into()));
        let mut t = tar_entry("../evil", b'0', 0o644, b"x", ""); t.extend(vec![0u8; 1024]);
        assert!(untar(&t).is_err());
        let mut l = tar_entry("pkg/l", b'2', 0o777, b"", "../../etc/passwd"); l.extend(vec![0u8; 1024]);
        assert!(untar(&l).is_err(), "a link leading out");
        let mut ok = tar_entry("pkg/sub/l", b'2', 0o777, b"", "../app"); ok.extend(vec![0u8; 1024]);
        assert!(untar(&ok).is_ok(), "a link to a sibling folder's file stays inside");
        let z = zip(&[crate::zip::e("../../x".into(), "x")]);
        assert!(unzip(&z).is_err());
    }
}
