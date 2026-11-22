//! A document of the index: a note of an Obsidian-style vault (front-matter, headings, `[[wiki links]]`, #tags), a
//! team note, or a piece of knowledge from elsewhere. What it says is split into fields, so a hit in a title counts more
//! than a hit somewhere in the text.

/// One document. `id` is its handle in a result ("vault:Concepts/Used/X.md", "R-1a2b3c"); `links` are the targets of
/// its `[[links]]` (and front-matter `links`) as written, resolved against the other documents by the index.
#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub id: String,
    pub source: String,
    pub path: String,
    pub title: String,
    pub aliases: Vec<String>,
    pub tags: Vec<String>,
    pub headings: Vec<String>,
    pub body: String,
    pub links: Vec<String>,
    pub project: String,
    pub kind: String,
    /// how much a hit on this document is worth against others (1 = as much as any): a generated changelog or task
    /// note says less than a hand-written concept or a curated piece of knowledge (see [`prior_of`])
    pub prior: f32,
}

impl Default for Doc {
    fn default() -> Doc { Doc { id: String::new(), source: String::new(), path: String::new(), title: String::new(), aliases: vec![], tags: vec![], headings: vec![], body: String::new(), links: vec![], project: String::new(), kind: String::new(), prior: 1.0 } }
}

/// The default worth of a note by its type: the notes a vault generates from other data (changelogs, tasks, maps of
/// content) mention everything and explain little, so a hit there counts for less than one in a written note.
pub fn prior_of(kind: &str, generated: bool) -> f32 {
    let by_kind = match kind { "changelog" => 0.6, "task" => 0.7, "moc" => 0.75, _ => 1.0 };
    if generated && by_kind == 1.0 { 0.85 } else { by_kind }
}

impl Doc {
    /// A markdown note (an Obsidian vault's or a team note): its front-matter's title, aliases, tags, type, project
    /// and links, its headings, its `[[links]]` and #tags. Without a title in the front-matter, the first `# ` heading,
    /// else the file name.
    pub fn from_markdown(id: &str, source: &str, path: &str, text: &str) -> Doc {
        let text = text.replace("\r\n", "\n");
        let (meta, body) = front_matter(&text);
        let get = |k: &str| meta.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone()).unwrap_or_default();
        let list = |k: &str| -> Vec<String> { get(k).into_iter().filter(|v| !v.is_empty()).collect() };
        let headings: Vec<String> = body.lines().filter_map(|l| { let t = l.trim_start(); let h = t.trim_start_matches('#'); (t.starts_with('#') && h.starts_with(' ') && t.len() - h.len() <= 6).then(|| h.trim().to_string()) }).collect();
        let stem = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md").to_string();
        let title = list("title").into_iter().next().or_else(|| body.lines().find_map(|l| l.strip_prefix("# ").map(|h| h.trim().to_string()))).unwrap_or(stem);
        let mut tags = list("tags");
        tags.extend(inline_tags(&body));
        tags.sort(); tags.dedup();
        let mut links: Vec<String> = list("links").iter().flat_map(|l| wiki_links(l)).collect();
        links.extend(wiki_links(&body));
        links.sort(); links.dedup();
        // the body as words: [[target|alias]] reads as its alias (or its target), the front-matter is gone
        let body = strip_links(&body);
        let kind = list("type").into_iter().next().unwrap_or_default();
        let generated = list("generated").first().map(|g| g == "true").unwrap_or(false);
        Doc { id: id.into(), source: source.into(), path: path.into(), title, aliases: list("aliases"), tags, headings, body, links,
            project: list("project").into_iter().next().unwrap_or_default(), prior: prior_of(&kind, generated), kind }
    }
}

/// The front-matter between `---` lines as (key, values): `key: value`, `key: [a, b]` and `key:` followed by `- item`
/// lines (quotes dropped); and the text after it.
fn front_matter(text: &str) -> (Vec<(String, Vec<String>)>, String) {
    let Some(rest) = text.strip_prefix("---\n") else { return (vec![], text.to_string()) };
    let Some(end) = rest.find("\n---") else { return (vec![], text.to_string()) };
    let unq = |s: &str| s.trim().trim_matches(|c| c == '"' || c == '\'').trim().to_string();
    let mut meta: Vec<(String, Vec<String>)> = vec![];
    for line in rest[..end].lines() {
        let t = line.trim_end();
        if let Some(item) = t.trim_start().strip_prefix("- ") {
            if let Some(last) = meta.last_mut() { last.1.push(unq(item)); }
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') { continue; } // a nested key: not ours
        let Some((k, v)) = t.split_once(':') else { continue };
        let v = v.trim();
        let vals = if let Some(inner) = v.strip_prefix('[').and_then(|x| x.strip_suffix(']')) { inner.split(',').map(unq).filter(|x| !x.is_empty()).collect() } else if v.is_empty() { vec![] } else { vec![unq(v)] };
        meta.push((k.trim().to_string(), vals));
    }
    let after = &rest[end + 4..];
    (meta, after.strip_prefix('\n').unwrap_or(after).to_string())
}

/// The targets of `[[target]]`, `[[target|alias]]`, `[[target#heading]]` (and embeds `![[…]]`) in a text.
pub fn wiki_links(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut rest = text;
    while let Some(i) = rest.find("[[") {
        let after = &rest[i + 2..];
        let Some(j) = after.find("]]") else { break };
        let inner = &after[..j];
        let target = inner.split(['|', '#']).next().unwrap_or("").trim();
        if !target.is_empty() && !target.contains('\n') { out.push(target.to_string()); }
        rest = &after[j + 2..];
    }
    out
}
fn strip_links(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("[[") {
        out.push_str(rest[..i].strip_suffix('!').unwrap_or(&rest[..i])); // an embed's `!`
        let after = &rest[i + 2..];
        let Some(j) = after.find("]]") else { out.push_str(&rest[i..]); return out };
        let inner = &after[..j];
        let shown = inner.split_once('|').map(|x| x.1).unwrap_or_else(|| inner.split('#').next().unwrap_or(inner));
        out.push_str(shown.rsplit('/').next().unwrap_or(shown));
        rest = &after[j + 2..];
    }
    out.push_str(rest);
    out
}
/// `#tag` and `#tag/sub` in a text (not a heading's `# `, not a colour or an anchor in a link).
fn inline_tags(text: &str) -> Vec<String> {
    let mut out = vec![];
    for line in text.lines() {
        if line.trim_start().starts_with("```") { continue; }
        let b: Vec<char> = line.chars().collect();
        for i in 0..b.len() {
            if b[i] != '#' || (i > 0 && !b[i - 1].is_whitespace()) { continue; }
            let tag: String = b[i + 1..].iter().take_while(|c| c.is_alphanumeric() || matches!(c, '/' | '-' | '_')).collect();
            if tag.chars().any(|c| c.is_alphabetic()) { out.push(tag); }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_obsidian_note_gives_its_title_aliases_tags_headings_and_links() {
        let text = "---\ntype: concept\ntitle: \"Content-Security-Policy\"\naliases: [CSP, csp header]\nproject: VibeRoller\nlinks:\n  - \"[[PGM products]]\"\ntags:\n  - type/concept\n  - concept/used\ncreated: 2026-10-27\n---\n\n# Content-Security-Policy\n\nA rule set; see [[Projects/VibeRoller/Overview|the hub]] and ![[diagram.png]]. #security\n\n## Related\n- [[PGM products]]\n";
        let d = Doc::from_markdown("vault:Concepts/Used/Content-Security-Policy.md", "vault", "Concepts/Used/Content-Security-Policy.md", text);
        assert_eq!(d.title, "Content-Security-Policy");
        assert_eq!(d.aliases, ["CSP", "csp header"]);
        assert_eq!(d.tags, ["concept/used", "security", "type/concept"]);
        assert_eq!(d.headings, ["Content-Security-Policy", "Related"]);
        assert_eq!(d.links, ["PGM products", "Projects/VibeRoller/Overview", "diagram.png"]);
        assert_eq!((d.project.as_str(), d.kind.as_str()), ("VibeRoller", "concept"));
        assert!(d.body.contains("see the hub and diagram.png") && !d.body.contains("type/concept"), "{}", d.body);
    }
    #[test]
    fn a_note_without_front_matter_takes_its_first_heading_or_its_file_name() {
        assert_eq!(Doc::from_markdown("n", "notes", "plans/next week.md", "Intro\n# The plan\ntext").title, "The plan");
        assert_eq!(Doc::from_markdown("n", "notes", "plans/next week.md", "just text, #42 is no tag").title, "next week");
        assert!(Doc::from_markdown("n", "notes", "x.md", "just text, #42 is no tag").tags.is_empty());
    }
}
