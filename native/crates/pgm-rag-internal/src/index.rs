//! The index and the lookup. What a query finds, and in what order:
//! 1. **Keywords, BM25F**: every field of a document (title, aliases, tags, headings, path, body) scored with its own
//!    weight and length normalisation, so a word in a title counts more than the same word deep in a long note.
//! 2. **Typos and partial words**: a query word the index does not know is matched to the indexed words that share
//!    most of its character trigrams (Dice similarity), at a lower weight.
//! 3. **Meaning, LSA**: the query folded into the latent space of the notes ([`crate::lsa`]), so a note that says the
//!    same thing in other words is found too.
//! 4. **Fusion**: the keyword score (against the best) and the meaning (above chance) combined (CombSUM), times the
//!    document's prior (a generated changelog or task note says less than a written one), lifted when the question's
//!    own words are in its title or aliases.
//! 5. **The link graph**: a hit lifts the notes it links to and the notes that link to it (one hop, shared by its
//!    links), so the notes around a strong hit come along when they are relevant themselves.
//! 6. **The project**: documents of the project being worked in are favoured a little.
//! 7. **A relevance floor**: nothing is returned that matches only by chance (too little of the query's weight, too
//!    far in meaning, too far below the best hit), so an unrelated question gets nothing rather than noise.
//! 8. **Diversity, MMR**: near-duplicates of a hit already taken give way to other relevant documents.
//! 9. **Snippets and a budget**: each hit's best passage, within a size budget for the whole answer.
use crate::lsa::{cosine, Lsa, Sparse};
use crate::note::Doc;
use crate::text;
use std::collections::{HashMap, HashSet};

/// Field weights (title, aliases, tags, headings, path, body) and length normalisation per field.
const FIELD_W: [f32; 6] = [3.0, 2.5, 2.0, 1.5, 0.8, 1.0];
const FIELD_B: [f32; 6] = [0.5, 0.5, 0.5, 0.5, 0.5, 0.75];
const K1: f32 = 1.2;
/// the keyword score's share of the fused score (the rest is the meaning)
const KW_SHARE: f32 = 0.65;
const LSA_DIMS: usize = 64;

/// What a lookup may return.
#[derive(Clone, Debug)]
pub struct Options {
    /// at most this many hits
    pub limit: usize,
    /// the snippets together stay within this many characters (0 = no budget)
    pub budget: usize,
    /// the project being worked in (its documents are favoured a little)
    pub project: String,
    /// only these sources (empty = all)
    pub sources: Vec<String>,
}
impl Default for Options { fn default() -> Self { Options { limit: 5, budget: 4000, project: String::new(), sources: vec![] } } }

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub id: String,
    pub source: String,
    pub path: String,
    pub title: String,
    pub kind: String,
    pub project: String,
    pub tags: Vec<String>,
    pub score: f32,
    pub snippet: String,
    /// the query's words it matched (stems), and the hit that lifted it through a link, if any
    pub matched: Vec<String>,
    pub via: Option<String>,
}

pub struct Index {
    docs: Vec<Doc>,
    vocab: HashMap<String, u32>,
    terms: Vec<String>,
    df: Vec<u32>,
    /// the document frequency weighted by the documents' priors, and their sum: what a word's rarity is computed from
    wdf: Vec<f32>,
    wn: f32,
    /// per document and field: term → frequency
    tf: Vec<[HashMap<u32, f32>; 6]>,
    len: Vec<[f32; 6]>,
    avg: [f32; 6],
    postings: HashMap<u32, Vec<u32>>,
    trigrams: HashMap<String, Vec<u32>>,
    lsa: Option<Lsa>,
    /// the documents each document is linked with (either way), resolved
    neighbours: Vec<Vec<u32>>,
    by_id: HashMap<String, usize>,
}

fn fields(d: &Doc) -> [String; 6] {
    [d.title.clone(), d.aliases.join(" "), d.tags.iter().map(|t| t.replace(['/', '-', '_'], " ")).collect::<Vec<_>>().join(" "), d.headings.join(" "), d.path.replace(['/', '-', '_', '.'], " "), d.body.clone()]
}
fn key(s: &str) -> String { s.trim().trim_end_matches(".md").to_lowercase() }

impl Index {
    pub fn build(docs: Vec<Doc>) -> Index {
        let mut vocab: HashMap<String, u32> = HashMap::new();
        let mut terms: Vec<String> = vec![];
        let mut tf: Vec<[HashMap<u32, f32>; 6]> = vec![];
        let mut len: Vec<[f32; 6]> = vec![];
        for d in &docs {
            let mut per: [HashMap<u32, f32>; 6] = Default::default();
            let mut l = [0.0f32; 6];
            for (f, text) in fields(d).iter().enumerate() {
                for t in text::terms(text) {
                    let id = *vocab.entry(t.clone()).or_insert_with(|| { terms.push(t.clone()); (terms.len() - 1) as u32 });
                    *per[f].entry(id).or_insert(0.0) += 1.0;
                    l[f] += 1.0;
                }
            }
            tf.push(per); len.push(l);
        }
        let n = docs.len().max(1) as f32;
        let mut avg = [0.0f32; 6];
        for l in &len { for f in 0..6 { avg[f] += l[f] / n; } }
        for a in &mut avg { if *a <= 0.0 { *a = 1.0; } }
        let mut df = vec![0u32; terms.len()];
        let mut wdf = vec![0f32; terms.len()];
        let wn: f32 = docs.iter().map(|d| d.prior).sum::<f32>().max(1.0);
        let mut postings: HashMap<u32, Vec<u32>> = HashMap::new();
        for (i, per) in tf.iter().enumerate() {
            let mut seen: HashSet<u32> = HashSet::new();
            for m in per.iter() { for &t in m.keys() { if seen.insert(t) { df[t as usize] += 1; wdf[t as usize] += docs[i].prior; postings.entry(t).or_default().push(i as u32); } } }
        }
        let mut trigrams: HashMap<String, Vec<u32>> = HashMap::new();
        for (i, t) in terms.iter().enumerate() { if t.chars().count() >= 3 { for g in text::trigrams(t) { trigrams.entry(g).or_default().push(i as u32); } } }
        // LSA over the terms that two or more documents share (a word in one note says nothing about co-occurrence)
        let rows: Vec<Vec<(u32, f32)>> = tf.iter().map(|per| {
            let mut w: HashMap<u32, f32> = HashMap::new();
            for (f, m) in per.iter().enumerate() { for (&t, &c) in m { if df[t as usize] >= 2 { *w.entry(t).or_insert(0.0) += FIELD_W[f] * c; } } }
            let mut row: Vec<(u32, f32)> = w.into_iter().map(|(t, c)| (t, (1.0 + c.ln()) * (n / df[t as usize] as f32).ln().max(0.0))).filter(|x| x.1 > 0.0).collect();
            let norm: f32 = row.iter().map(|x| x.1 * x.1).sum::<f32>().sqrt();
            if norm > 0.0 { for x in &mut row { x.1 /= norm; } }
            row.sort_by_key(|x| x.0);
            row
        }).collect();
        // k grows with the corpus: near the document count, every note is its own direction and nothing generalises
        let lsa = Lsa::fit(&Sparse { rows, cols: terms.len() }, (docs.len() / 3).clamp(2, LSA_DIMS));
        // the links, resolved by title, alias, path or file name (case-insensitive)
        let mut names: HashMap<String, usize> = HashMap::new();
        for (i, d) in docs.iter().enumerate() {
            let stem = d.path.rsplit('/').next().unwrap_or(&d.path).to_string();
            for k in [key(&d.title), key(&d.path), key(&stem), key(&d.id)].into_iter().chain(d.aliases.iter().map(|a| key(a))) { if !k.is_empty() { names.entry(k).or_insert(i); } }
        }
        let mut neighbours: Vec<Vec<u32>> = vec![vec![]; docs.len()];
        for (i, d) in docs.iter().enumerate() {
            for l in &d.links {
                let k = key(l);
                let hit = names.get(&k).or_else(|| names.get(&key(k.rsplit('/').next().unwrap_or(&k))));
                if let Some(&j) = hit { if j != i { neighbours[i].push(j as u32); neighbours[j].push(i as u32); } }
            }
        }
        for nb in &mut neighbours { nb.sort(); nb.dedup(); }
        let by_id = docs.iter().enumerate().map(|(i, d)| (d.id.clone(), i)).collect();
        Index { docs, vocab, terms, df, wdf, wn, tf, len, avg, postings, trigrams, lsa, neighbours, by_id }
    }
    pub fn len(&self) -> usize { self.docs.len() }
    pub fn is_empty(&self) -> bool { self.docs.is_empty() }
    pub fn get(&self, id: &str) -> Option<&Doc> { self.by_id.get(id).map(|&i| &self.docs[i]) }
    pub fn docs(&self) -> &[Doc] { &self.docs }

    /// How rare a word is (BM25's idf), counting a generated note's use of it at that note's prior: "board" is in every
    /// generated task note of a vault, yet rare in what people wrote, and that is what a question means by it.
    fn idf(&self, t: u32) -> f32 { let df = self.wdf[t as usize]; (1.0 + (self.wn - df + 0.5) / (df + 0.5)).ln() }
    /// The query as weighted terms: its own (stemmed) words, and for a word the index does not know, the indexed words
    /// most like it (trigrams, edits); and the query's whole weight, in which a word nothing matches counts as a rare
    /// one (so one chance match of a long question is not "the whole question").
    fn query_terms(&self, query: &str) -> (Vec<(u32, f32)>, f32) {
        let mut out: HashMap<u32, f32> = HashMap::new();
        let rare = (1.0 + (self.wn - 0.5) / 1.5).ln();
        let mut weight = 0.0f32;
        let mut seen: HashSet<String> = HashSet::new();
        for w in text::terms(query) {
            if !seen.insert(w.clone()) { continue; }
            if let Some(&t) = self.vocab.get(&w) { let e = out.entry(t).or_insert(0.0); *e = e.max(1.0); weight += self.idf(t); continue; }
            if w.chars().count() < 4 { weight += rare; continue; }
            let g = text::trigrams(&w);
            let mut cand: HashMap<u32, u32> = HashMap::new();
            for x in &g { if let Some(ts) = self.trigrams.get(x) { for &t in ts { *cand.entry(t).or_insert(0) += 1; } } }
            // the words that share some trigrams, kept when they are alike by trigrams or by edits (a swapped pair)
            // (a short word needs to be closer: "recipe" is not "receipt")
            let need = if w.chars().count() < 7 { 0.8 } else { 0.62 };
            let mut best: Vec<(u32, f32)> = cand.into_iter().filter(|(_, c)| *c >= 2).map(|(t, _)| (t, text::likeness(&w, &self.terms[t as usize]))).filter(|x| x.1 >= need).collect();
            best.sort_by(|a, b| b.1.total_cmp(&a.1));
            match best.first() { Some(&(t, _)) => weight += self.idf(t), None => weight += rare }
            for (t, s) in best.into_iter().take(2) { let e = out.entry(t).or_insert(0.0); *e = e.max(0.7 * s); }
        }
        let mut v: Vec<(u32, f32)> = out.into_iter().collect();
        v.sort_by_key(|x| x.0);
        (v, weight)
    }
    fn bm25f(&self, d: usize, q: &[(u32, f32)]) -> (f32, f32, Vec<u32>) {
        let (mut score, mut matched_idf, mut matched) = (0.0, 0.0, vec![]);
        for &(t, w) in q {
            let mut tfp = 0.0;
            for f in 0..6 {
                if let Some(&c) = self.tf[d][f].get(&t) { tfp += FIELD_W[f] * c / (1.0 - FIELD_B[f] + FIELD_B[f] * self.len[d][f] / self.avg[f]); }
            }
            if tfp > 0.0 { let idf = self.idf(t); score += w * idf * tfp * (K1 + 1.0) / (K1 + tfp); matched_idf += w * idf; matched.push(t); }
        }
        (score, matched_idf, matched)
    }

    /// The documents that answer `query`, best first (see the module's description for how).
    pub fn search(&self, query: &str, opt: &Options) -> Vec<Hit> {
        let (q, total_idf) = self.query_terms(query);
        if q.is_empty() || self.docs.is_empty() { return vec![]; }
        let allowed = |d: usize| opt.sources.is_empty() || opt.sources.iter().any(|s| *s == self.docs[d].source);
        // 1-2: keywords
        let mut cand: HashSet<usize> = HashSet::new();
        for &(t, _) in &q { if let Some(p) = self.postings.get(&t) { cand.extend(p.iter().map(|&d| d as usize)); } }
        let mut kw: HashMap<usize, (f32, f32, Vec<u32>)> = HashMap::new();
        for d in cand.into_iter().filter(|&d| allowed(d)) { let s = self.bm25f(d, &q); if s.0 > 0.0 { kw.insert(d, s); } }
        // 3: meaning
        let qv: Option<Vec<f32>> = self.lsa.as_ref().map(|l| {
            let n = self.docs.len() as f32;
            l.fold(&q.iter().map(|&(t, w)| (t, w * (n / self.df[t as usize].max(1) as f32).ln().max(0.0))).collect::<Vec<_>>())
        });
        let sem: HashMap<usize, f32> = match (&self.lsa, &qv) {
            (Some(l), Some(v)) if v.iter().any(|x| *x != 0.0) => (0..self.docs.len()).filter(|&d| allowed(d)).map(|d| (d, cosine(v, &l.docs[d]))).filter(|x| x.1 >= 0.2).collect(),
            _ => HashMap::new(),
        };
        // 4: fusion: the keyword score (against the best one) and the meaning (above chance) together, worth the
        // document's prior, and more when the question's own words are in its title or aliases
        let best_kw = kw.values().map(|x| x.0).fold(0.0f32, f32::max).max(1e-6);
        let exact: HashSet<u32> = q.iter().filter(|x| x.1 >= 1.0).map(|x| x.0).collect();
        let mut fused: HashMap<usize, f32> = HashMap::new();
        for d in kw.keys().chain(sem.keys()).copied().collect::<HashSet<_>>() {
            let k = kw.get(&d).map(|x| x.0 / best_kw).unwrap_or(0.0);
            let m = sem.get(&d).map(|c| ((c - 0.2) / 0.8).max(0.0)).unwrap_or(0.0);
            let in_title = exact.iter().filter(|t| self.tf[d][0].contains_key(t) || self.tf[d][1].contains_key(t)).count();
            let frac = if exact.is_empty() { 0.0 } else { in_title as f32 / exact.len() as f32 };
            let title = if in_title >= 2 || (exact.len() <= 2 && in_title >= 1) { 1.0 + 0.8 * frac } else { 1.0 };
            fused.insert(d, (KW_SHARE * k + (1.0 - KW_SHARE) * m) * self.docs[d].prior * title);
        }
        // 7 (own evidence): enough of the query's weight, or close in meaning
        let evidence = |d: usize| -> bool {
            let k = kw.get(&d);
            let cover = k.map(|x| x.1 / total_idf.max(1e-6)).unwrap_or(0.0);
            let distinct = k.map(|x| x.2.len()).unwrap_or(0);
            cover >= 0.25 || distinct >= 3 || sem.get(&d).copied().unwrap_or(0.0) >= 0.45
        };
        // 5: the link graph
        let mut lifted: HashMap<usize, (f32, usize)> = HashMap::new();
        for (&d, &s) in &fused {
            let nb = &self.neighbours[d];
            if nb.is_empty() { continue; }
            let share = 0.5 * s / (nb.len() as f32).sqrt();
            for &e in nb { let e = e as usize; if allowed(e) { let x = lifted.entry(e).or_insert((0.0, d)); if share > x.0 { *x = (share, d); } } }
        }
        let mut scored: Vec<(usize, f32, Option<usize>)> = fused.keys().chain(lifted.keys()).copied().collect::<HashSet<_>>().into_iter().filter(|&d| evidence(d)).map(|d| {
            let own = fused.get(&d).copied().unwrap_or(0.0);
            let (lift, from) = lifted.get(&d).copied().map(|(l, f)| (l, Some(f))).unwrap_or((0.0, None));
            let mut s = own + lift;
            // 6: the project
            let doc = &self.docs[d];
            if !opt.project.is_empty() && (doc.project.eq_ignore_ascii_case(&opt.project) || doc.path.to_lowercase().starts_with(&format!("projects/{}/", opt.project.to_lowercase()))) { s *= 1.15; }
            (d, s, if lift > own { from } else { None })
        }).collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let Some(best) = scored.first().map(|x| x.1) else { return vec![] };
        // far below the best hit is noise, unless it is close in meaning (a note in other words never scores like a
        // title hit, yet it is what LSA is for)
        scored.retain(|x| x.1 >= 0.3 * best || sem.get(&x.0).copied().unwrap_or(0.0) >= 0.5);
        // 8: diversity
        let sim = |a: usize, b: usize| -> f32 {
            match &self.lsa { Some(l) => cosine(&l.docs[a], &l.docs[b]).max(0.0), None => {
                let ta: HashSet<&u32> = self.tf[a][5].keys().collect(); let tb: HashSet<&u32> = self.tf[b][5].keys().collect();
                ta.intersection(&tb).count() as f32 / ta.union(&tb).count().max(1) as f32 } }
        };
        let mut picked: Vec<(usize, f32, Option<usize>)> = vec![];
        let mut pool = scored;
        let mut used = 0usize;
        while !pool.is_empty() && picked.len() < opt.limit.max(1) {
            let (bi, _) = pool.iter().enumerate().map(|(i, x)| { let red = picked.iter().map(|p| sim(x.0, p.0)).fold(0.0f32, f32::max); (i, 0.75 * x.1 / best - 0.25 * red) }).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            let x = pool.remove(bi);
            // 9: the budget
            let snip = self.snippet(x.0, &q);
            if opt.budget > 0 && used + snip.len() > opt.budget && !picked.is_empty() { break; }
            used += snip.len();
            picked.push(x);
        }
        picked.into_iter().map(|(d, s, from)| {
            let doc = &self.docs[d];
            Hit { id: doc.id.clone(), source: doc.source.clone(), path: doc.path.clone(), title: doc.title.clone(), kind: doc.kind.clone(), project: doc.project.clone(), tags: doc.tags.clone(), score: s,
                snippet: self.snippet(d, &q), matched: kw.get(&d).map(|k| k.2.iter().map(|&t| self.terms[t as usize].clone()).collect()).unwrap_or_default(), via: from.map(|f| self.docs[f].id.clone()) }
        }).collect()
    }

    /// A document's passage that matches the query best (a paragraph, cut to about 320 characters at a word).
    fn snippet(&self, d: usize, q: &[(u32, f32)]) -> String {
        let want: HashMap<&str, f32> = q.iter().map(|&(t, w)| (self.terms[t as usize].as_str(), w * self.idf(t))).collect();
        let body = &self.docs[d].body;
        let paras: Vec<&str> = body.split("\n\n").map(str::trim).filter(|p| !p.is_empty() && !p.starts_with("---")).collect();
        let score = |p: &str| -> f32 { let mut seen = HashSet::new(); text::terms(p).into_iter().filter(|t| seen.insert(t.clone())).map(|t| want.get(t.as_str()).copied().unwrap_or(0.0)).sum() };
        let best = paras.iter().copied().max_by(|a, b| score(a).total_cmp(&score(b))).unwrap_or("");
        let flat = best.split_whitespace().collect::<Vec<_>>().join(" ");
        if flat.chars().count() <= 320 { return flat; }
        let mut out = String::new();
        for w in flat.split(' ') { if out.chars().count() + w.chars().count() > 318 { break; } if !out.is_empty() { out.push(' '); } out.push_str(w); }
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn note(id: &str, title: &str, body: &str, links: &[&str]) -> Doc {
        Doc { id: id.into(), source: "vault".into(), path: format!("Notes/{title}.md"), title: title.into(), body: body.into(), links: links.iter().map(|l| l.to_string()).collect(), ..Default::default() }
    }
    fn corpus() -> Vec<Doc> {
        vec![
            note("w", "Worktree law", "Never build on a stale worktree: check it first, then update it when it is behind.", &[]),
            note("d", "Dev hub law", "Develop deploys to the dev hub; live only gets what ran on dev. Ship through dev first.", &["Worktree law"]),
            note("r", "Release checklist", "Bump the version, regenerate the lock, build locked, then ship the release to production.", &[]),
            note("s", "Shipping", "We ship and deploy together: every deploy ships a release that was tested.", &[]),
            note("c", "Calendar", "Tasks with a due date are calendar entries; the calendar shows them by day.", &[]),
            note("m", "Meetings", "The meeting agenda goes in a team note before the meeting starts.", &["Calendar"]),
            note("p", "Board priorities", "P1 is the highest priority, P5 the lowest; the board sorts by priority then task number.", &[]),
        ]
    }
    #[test]
    fn a_keyword_query_finds_its_note_first_and_says_which_words_matched() {
        let ix = Index::build(corpus());
        let hits = ix.search("how do I check if my worktree is stale?", &Options::default());
        assert_eq!(hits[0].id, "w", "{hits:?}");
        assert!(hits[0].matched.contains(&"worktre".to_string()) && hits[0].snippet.contains("stale worktree"));
    }
    #[test]
    fn a_typo_or_a_partial_word_still_finds_the_note() {
        let ix = Index::build(corpus());
        assert_eq!(ix.search("wroktree", &Options::default())[0].id, "w");
        assert_eq!(ix.search("calender entries", &Options::default())[0].id, "c");
    }
    #[test]
    fn an_unrelated_question_gets_nothing_rather_than_noise() {
        let ix = Index::build(corpus());
        assert!(ix.search("banana smoothie recipe with oat milk", &Options::default()).is_empty());
        assert!(ix.search("the and of", &Options::default()).is_empty(), "filler words only");
    }
    #[test]
    fn a_title_hit_counts_more_than_the_same_word_in_a_body() {
        let ix = Index::build(corpus());
        let hits = ix.search("calendar", &Options::default());
        assert_eq!(hits[0].id, "c");
    }
    #[test]
    fn a_strong_hit_lifts_the_note_it_links_to_and_says_through_which() {
        let ix = Index::build(corpus());
        // "dev hub" is the Dev hub law's; it links to the Worktree law, which matches "check" weakly by itself
        let hits = ix.search("dev hub deploys develop, check first", &Options { limit: 5, ..Default::default() });
        assert_eq!(hits[0].id, "d", "{hits:?}");
        assert!(hits.iter().any(|h| h.id == "w"), "{hits:?}");
    }
    #[test]
    fn the_project_being_worked_in_is_favoured_and_sources_can_be_chosen() {
        let mut docs = corpus();
        let mut a = note("pa", "Deploy notes A", "deploy the release to production carefully", &[]); a.project = "Alpha".into();
        let mut b = note("pb", "Deploy notes B", "deploy the release to production carefully", &[]); b.project = "Beta".into(); b.source = "notes".into();
        docs.push(a); docs.push(b);
        let ix = Index::build(docs);
        let alpha = ix.search("deploy release production", &Options { project: "Alpha".into(), ..Default::default() });
        let beta = ix.search("deploy release production", &Options { project: "Beta".into(), ..Default::default() });
        assert!(alpha.iter().position(|h| h.id == "pa") < alpha.iter().position(|h| h.id == "pb"), "{alpha:?}");
        assert!(beta.iter().position(|h| h.id == "pb") < beta.iter().position(|h| h.id == "pa"), "{beta:?}");
        assert!(ix.search("deploy release production", &Options { sources: vec!["notes".into()], ..Default::default() }).iter().all(|h| h.source == "notes"));
    }
    #[test]
    fn near_duplicates_give_way_to_other_relevant_notes_within_the_budget() {
        let mut docs = corpus();
        docs.push(note("w2", "Worktree law (copy)", "Never build on a stale worktree: check it first, then update it when it is behind.", &[]));
        let ix = Index::build(docs);
        let hits = ix.search("stale worktree check, and the dev hub", &Options { limit: 3, ..Default::default() });
        let ids: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
        assert!(ids.contains(&"d"), "a different relevant note is in the top three: {ids:?}");
        let small = ix.search("stale worktree check, and the dev hub", &Options { limit: 5, budget: 120, ..Default::default() });
        assert!(!small.is_empty() && small.iter().map(|h| h.snippet.len()).sum::<usize>() <= 120 + small[0].snippet.len());
    }
    #[test]
    fn a_note_found_by_meaning_shares_no_word_with_the_question() {
        // "ship" appears with "deploy" and "release" across the notes; the Release checklist is found for "shipping"
        // questions through LSA as well as keywords, and the meaning ranking alone reaches a deploy-only note
        let mut docs = corpus();
        docs.push(note("x", "Auto-deploy", "The auto-deploy health-checks a deploy and rolls the release back by itself.", &[]));
        let ix = Index::build(docs);
        assert!(ix.lsa.is_some());
        let hits = ix.search("ship it", &Options { limit: 6, ..Default::default() });
        assert!(hits.iter().any(|h| h.id == "x"), "found by meaning: {hits:?}");
        assert!(!hits.iter().any(|h| h.id == "c" || h.id == "m" || h.id == "p"), "nothing about calendars or priorities: {hits:?}");
    }
}
