//! SHA256SUMS (the `sha256sum` format: `<64 hex>  <name>`, or `<64 hex> *<name>` in binary mode): a release's checksums.
use pgm_core_internal::{crypto, Error, Result};

/// The checksum SHA256SUMS lists for a file name (lower case), if it lists one.
pub fn want(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (h, n) = l.trim_end_matches('\r').split_once(char::is_whitespace)?;
        let n = n.trim_start().trim_start_matches('*');
        (n == name && h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())).then(|| h.to_ascii_lowercase())
    })
}
/// The bytes are the file SHA256SUMS lists under that name; else an error that says so (and nothing may be installed).
pub fn check(sums: &str, name: &str, bytes: &[u8]) -> Result<String> {
    let w = want(sums, name).ok_or_else(|| Error::msg(format!("{name} is not listed in SHA256SUMS: nothing was installed.")))?;
    let got = crypto::sha256_hex(bytes);
    if got != w { return Err(Error::msg(format!("{name} failed its sha256 check (got {got}, expected {w}): nothing was installed."))); }
    Ok(got)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sums_are_read_and_checked() {
        let a = crypto::sha256_hex(b"a");
        let sums = format!("{a}  jcodepgm-linux-x86_64\r\n{}  *x.exe\nnot a line\n", crypto::sha256_hex(b"x").to_uppercase());
        assert_eq!(want(&sums, "jcodepgm-linux-x86_64"), Some(a.clone()));
        assert_eq!(want(&sums, "x.exe"), Some(crypto::sha256_hex(b"x")));
        assert_eq!(want(&sums, "other"), None);
        assert!(check(&sums, "jcodepgm-linux-x86_64", b"a").is_ok());
        assert!(check(&sums, "jcodepgm-linux-x86_64", b"b").unwrap_err().to_string().contains("failed its sha256 check"));
        assert!(check(&sums, "missing", b"a").unwrap_err().to_string().contains("not listed"));
    }
}
