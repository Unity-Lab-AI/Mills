//! A Windows Scheduled Task for one program, the same builder for every program that keeps itself running this way
//! (the AI host's start at boot, a linked machine's service: pgm-net-internal's `machine::service`):
//! - [`xml`]: the task's XML (pure): a logon trigger for the person always; with `at_boot` also a boot trigger 30 s after
//!   boot and the person's own account without a password (LogonType S4U: it runs as them, with their profile, whether
//!   anyone signs in or not; registering that needs administrator rights once), else their interactive token (only while
//!   they are signed in). Least privilege, one instance, never stopped for batteries or time, restarted when it fails.
//! - [`parse`]: what a task's XML (`schtasks /Query /TN <name> /XML`) says: the program, enabled, the boot trigger.
//! - [`create`] / [`query_xml`] / [`exists`] / [`delete`]: `schtasks`, with the XML handed over as UTF-16LE with a BOM
//!   (what schtasks reads without guessing).
use crate::proc::std_command;

/// What a task runs and how.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TaskDef {
    /// RegistrationInfo/Description
    pub description: String,
    /// the account it runs as and whose sign-in starts it (`DOMAIN\user`; [`current_account`])
    pub account: String,
    /// the program (absolute path, not quoted)
    pub command: String,
    /// its arguments, one string, quoted where needed
    pub args: String,
    /// the working folder ("" = none)
    pub working_dir: String,
    /// also at boot (30 s after), as the account without a password (S4U): needs administrator rights to register
    pub at_boot: bool,
    /// how many times it is restarted (a minute apart) when it fails
    pub restart_count: u32,
    /// hidden in the Task Scheduler's list
    pub hidden: bool,
}

/// Text for an XML element or attribute: & < > " ' escaped.
pub fn esc(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;") }
fn unesc(s: &str) -> String { s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&") }

/// The task's XML (Task Scheduler schema 1.2), declared UTF-16: write it with [`utf16le_bom`].
pub fn xml(t: &TaskDef) -> String {
    let account = esc(&t.account);
    let boot = if t.at_boot { "\n    <BootTrigger><Enabled>true</Enabled><Delay>PT30S</Delay></BootTrigger>" } else { "" };
    let logon_type = if t.at_boot { "S4U" } else { "InteractiveToken" };
    let args = if t.args.is_empty() { String::new() } else { format!("<Arguments>{}</Arguments>", esc(&t.args)) };
    let wd = if t.working_dir.is_empty() { String::new() } else { format!("<WorkingDirectory>{}</WorkingDirectory>", esc(&t.working_dir)) };
    format!(
"<?xml version=\"1.0\" encoding=\"UTF-16\"?>
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">
  <RegistrationInfo><Description>{desc}</Description></RegistrationInfo>
  <Triggers>
    <LogonTrigger><Enabled>true</Enabled><UserId>{account}</UserId></LogonTrigger>{boot}
  </Triggers>
  <Principals><Principal id=\"Author\"><UserId>{account}</UserId><LogonType>{logon_type}</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>{hidden}</Hidden>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <RestartOnFailure><Interval>PT1M</Interval><Count>{count}</Count></RestartOnFailure>
  </Settings>
  <Actions Context=\"Author\"><Exec><Command>{cmd}</Command>{args}{wd}</Exec></Actions>
</Task>
", desc = esc(&t.description), hidden = t.hidden, count = t.restart_count.max(1), cmd = esc(&t.command))
}

/// The text as UTF-16LE with a byte-order mark (how a task's XML file is written for schtasks).
pub fn utf16le_bom(s: &str) -> Vec<u8> { let mut v = vec![0xFF, 0xFE]; for u in s.encode_utf16() { v.extend_from_slice(&u.to_le_bytes()); } v }

/// A program's output as text: UTF-16LE (a BOM, or the NULs of ASCII in UTF-16) is read as such, anything else as UTF-8.
pub fn decode_output(b: &[u8]) -> String {
    let bom = b.starts_with(&[0xFF, 0xFE]);
    let looks16 = b.len() >= 4 && b.len() % 2 == 0 && b.iter().skip(1).step_by(2).take(64).filter(|x| **x == 0).count() * 2 > b.len().min(128) / 2;
    if bom || looks16 {
        let body = if bom { &b[2..] } else { b };
        let units: Vec<u16> = body.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&units);
    }
    String::from_utf8_lossy(b).to_string()
}

/// What a task's XML says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TaskInfo {
    /// the program its (first) Exec action starts, unquoted
    pub command: Option<String>,
    /// the task is enabled (Settings/Enabled is not false)
    pub enabled: bool,
    /// it has an enabled boot trigger
    pub at_boot: bool,
    /// it has an enabled logon trigger
    pub at_logon: bool,
    /// the principal's LogonType (S4U, InteractiveToken, Password …; "" when not said)
    pub logon_type: String,
}
fn between<'a>(s: &'a str, open: &str, close: &str) -> Option<&'a str> { let i = s.find(open)? + open.len(); let j = s[i..].find(close)?; Some(&s[i..i + j]) }
/// The body of the first `<tag …>…</tag>` (also `<tag/>`: empty), attributes skipped.
fn element<'a>(s: &'a str, tag: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = s[from..].find(&format!("<{tag}")) {
        let start = from + i + tag.len() + 1;
        let next = s[start..].chars().next().unwrap_or(' ');
        if next == '>' || next == ' ' || next == '/' || next == '\t' || next == '\r' || next == '\n' {
            let gt = start + s[start..].find('>')?;
            if s[..gt].ends_with('/') { return Some(""); }
            let end = s[gt + 1..].find(&format!("</{tag}>")).map(|j| gt + 1 + j)?;
            return Some(&s[gt + 1..end]);
        }
        from = start;
    }
    None
}
/// Reads a task's XML (pure).
pub fn parse(xml: &str) -> TaskInfo {
    let off = |body: &str| between(body, "<Enabled>", "</Enabled>").map(|v| v.trim().eq_ignore_ascii_case("false")).unwrap_or(false);
    let command = element(xml, "Exec").and_then(|e| between(e, "<Command>", "</Command>")).map(|c| unesc(c.trim()).trim_matches('"').to_string()).filter(|c| !c.is_empty());
    // Settings/Enabled, not a trigger's: the Settings block alone
    let enabled = element(xml, "Settings").map(|s| { let s = element(s, "IdleSettings").map(|i| s.replace(i, "")).unwrap_or_else(|| s.to_string()); !off(&s) }).unwrap_or(true);
    let at_boot = element(xml, "BootTrigger").map(|b| !off(b)).unwrap_or(false);
    let at_logon = element(xml, "LogonTrigger").map(|b| !off(b)).unwrap_or(false);
    let logon_type = between(xml, "<LogonType>", "</LogonType>").map(|v| v.trim().to_string()).unwrap_or_default();
    TaskInfo { command, enabled, at_boot, at_logon, logon_type }
}

/// The signed-in account as the Task Scheduler names it: `DOMAIN\user` (USERDOMAIN / USERNAME).
pub fn current_account() -> String {
    let user = std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default();
    match std::env::var("USERDOMAIN") { Ok(d) if !d.is_empty() && !user.contains('\\') => format!("{d}\\{user}"), _ => user }
}

fn schtasks(args: &[&str]) -> (bool, String) {
    match std_command("schtasks").args(args).output() {
        Ok(o) => (o.status.success(), format!("{}{}", decode_output(&o.stdout), decode_output(&o.stderr))),
        Err(e) => (false, e.to_string()),
    }
}
/// Creates (or replaces, /F) the task `name` from [`xml`]: the XML goes through a temporary UTF-16LE file.
pub fn create(name: &str, t: &TaskDef) -> Result<(), String> {
    let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let tmp = std::env::temp_dir().join(format!("{safe}-{}.task.xml", std::process::id()));
    std::fs::write(&tmp, utf16le_bom(&xml(t))).map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
    let (ok, out) = schtasks(&["/Create", "/TN", name, "/XML", &tmp.display().to_string(), "/F"]);
    let _ = std::fs::remove_file(&tmp);
    if ok { Ok(()) } else { Err(out.trim().lines().last().unwrap_or("schtasks failed").to_string()) }
}
/// The task's XML as Windows keeps it, or None when there is no such task (or no schtasks: not Windows).
pub fn query_xml(name: &str) -> Option<String> { let (ok, out) = schtasks(&["/Query", "/TN", name, "/XML"]); if ok && out.contains("<Task") { Some(out) } else { None } }
/// Is there a task of that name?
pub fn exists(name: &str) -> bool { schtasks(&["/Query", "/TN", name]).0 }
/// Ends and deletes the task: true when it is gone (or was never there).
pub fn delete(name: &str) -> bool {
    if !exists(name) { return true; }
    let _ = schtasks(&["/End", "/TN", name]);
    schtasks(&["/Delete", "/TN", name, "/F"]).0
}

#[cfg(test)]
mod tests {
    use super::*;
    fn def() -> TaskDef {
        TaskDef { description: "VibeRoller AI Host: lends this PC's AI".into(), account: "PC-1\\person".into(), command: "C:\\Users\\person\\AppData\\Local\\VibeRoller\\AIHost\\vr-hostw.exe".into(),
            args: "run --config \"C:\\Users\\person\\AppData\\Local\\VibeRoller\\AIHost\\ai-node.json\"".into(), working_dir: "C:\\Users\\person\\AppData\\Local\\VibeRoller\\AIHost".into(), at_boot: false, restart_count: 999, hidden: false }
    }
    #[test]
    fn the_xml_escapes_and_has_the_boot_trigger_only_at_boot() {
        let mut d = def();
        d.command = "C:\\A&B <x>\\vr-hostw.exe".into(); d.description = "Tom's \"host\"".into();
        let x = xml(&d);
        assert!(x.contains("<Command>C:\\A&amp;B &lt;x&gt;\\vr-hostw.exe</Command>"), "{x}");
        assert!(x.contains("<Arguments>run --config &quot;C:\\Users"), "{x}");
        assert!(x.contains("<Description>Tom&apos;s &quot;host&quot;</Description>"));
        assert!(x.contains("<WorkingDirectory>C:\\Users\\person\\AppData\\Local\\VibeRoller\\AIHost</WorkingDirectory>"));
        assert!(x.contains("<LogonTrigger><Enabled>true</Enabled><UserId>PC-1\\person</UserId></LogonTrigger>"));
        assert!(!x.contains("BootTrigger") && x.contains("<LogonType>InteractiveToken</LogonType>") && !x.contains("S4U"));
        for s in ["<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>", "<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>", "<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>", "<AllowHardTerminate>true</AllowHardTerminate>", "<StartWhenAvailable>true</StartWhenAvailable>", "<RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>", "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>", "<RestartOnFailure><Interval>PT1M</Interval><Count>999</Count></RestartOnFailure>", "<Enabled>true</Enabled>", "<RunLevel>LeastPrivilege</RunLevel>"] { assert!(x.contains(s), "{s} in {x}"); }
        assert!(!x.contains("HighestAvailable") && !x.contains("S-1-5-18"));
        d.at_boot = true;
        let b = xml(&d);
        assert!(b.contains("<BootTrigger><Enabled>true</Enabled><Delay>PT30S</Delay></BootTrigger>") && b.contains("<LogonTrigger>"));
        assert!(b.contains("<LogonType>S4U</LogonType>") && !b.contains("InteractiveToken"));
        // what we write, we read back
        let i = parse(&b);
        assert_eq!(i, TaskInfo { command: Some("C:\\A&B <x>\\vr-hostw.exe".into()), enabled: true, at_boot: true, at_logon: true, logon_type: "S4U".into() });
        assert!(!parse(&x).at_boot && parse(&x).at_logon);
    }
    #[test]
    fn utf16_out_and_in() {
        let b = utf16le_bom("<Task>ä</Task>");
        assert_eq!(&b[..4], &[0xFF, 0xFE, b'<', 0]);
        assert_eq!(decode_output(&b), "<Task>ä</Task>");
        let no_bom: Vec<u8> = "<?xml version".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(decode_output(&no_bom), "<?xml version");
        assert_eq!(decode_output("plain ascii ok".as_bytes()), "plain ascii ok");
        assert_eq!(decode_output("ü".as_bytes()), "ü");
    }
    /// What `schtasks /Query /TN "VibeRoller AI Host" /XML` prints for a task Windows keeps (its own export: other
    /// elements, a trigger turned off, the task disabled from the Task Scheduler, a quoted command).
    const QUERIED: &str = r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Date>2026-12-11T09:12:44</Date>
    <Author>PC-1\person</Author>
    <URI>\VibeRoller AI Host</URI>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>PC-1\person</UserId>
    </LogonTrigger>
    <BootTrigger>
      <Enabled>false</Enabled>
      <Delay>PT30S</Delay>
    </BootTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>S-1-5-21-1111-2222-3333-1001</UserId>
      <LogonType>S4U</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <IdleSettings>
      <StopOnIdleEnd>true</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>false</Enabled>
    <Hidden>false</Hidden>
    <RestartOnFailure>
      <Interval>PT1M</Interval>
      <Count>999</Count>
    </RestartOnFailure>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>"C:\Users\person\Downloads\VibeRoller\vr-hostw.exe"</Command>
      <Arguments>run --config "C:\x\ai-node.json"</Arguments>
    </Exec>
  </Actions>
</Task>
"#;
    #[test]
    fn a_queried_task_is_read() {
        let i = parse(QUERIED);
        assert_eq!(i.command.as_deref(), Some("C:\\Users\\person\\Downloads\\VibeRoller\\vr-hostw.exe"));
        assert!(!i.enabled, "disabled in the Task Scheduler");
        assert!(!i.at_boot, "its boot trigger is turned off");
        assert!(i.at_logon && i.logon_type == "S4U");
        let on = QUERIED.replace("<Enabled>false</Enabled>\n    <Hidden>", "<Enabled>true</Enabled>\n    <Hidden>").replace("<Enabled>false</Enabled>\n      <Delay>", "<Enabled>true</Enabled>\n      <Delay>");
        let i = parse(&on);
        assert!(i.enabled && i.at_boot);
        // a self-closing boot trigger counts; no task text at all says nothing
        assert!(parse("<Task><Triggers><BootTrigger/></Triggers><Actions><Exec><Command>a.exe</Command></Exec></Actions></Task>").at_boot);
        assert_eq!(parse(""), TaskInfo { enabled: true, ..Default::default() });
    }
}
