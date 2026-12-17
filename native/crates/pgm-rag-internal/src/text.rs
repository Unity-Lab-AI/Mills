//! Words: lowercased, split on anything that is not a letter or a digit, common English filler words dropped, and each
//! word stemmed (the Porter stemmer: "deploying", "deployed", "deploys" all become "deploy") so a question and a note
//! match on what they mean rather than on the exact form. Trigrams of a word let a typo or a partial word find it.

/// English words too common to say what a text is about.
const STOP: &[&str] = &[
    "a", "about", "above", "after", "again", "against", "all", "also", "am", "an", "and", "any", "are", "as", "at", "be", "because", "been",
    "before", "being", "below", "between", "both", "but", "by", "can", "could", "did", "do", "does", "doing", "down", "during", "each", "else",
    "etc", "every", "few", "for", "from", "further", "get", "got", "had", "has", "have", "having", "he", "her", "here", "hers", "him", "his",
    "how", "i", "if", "in", "into", "is", "it", "its", "itself", "just", "let", "like", "may", "me", "might", "more", "most", "much", "must",
    "my", "no", "nor", "not", "now", "of", "off", "on", "once", "one", "only", "or", "other", "our", "ours", "out", "over", "own", "same",
    "shall", "she", "should", "so", "some", "such", "than", "that", "the", "their", "them", "then", "there", "these", "they", "this", "those",
    "through", "to", "too", "under", "until", "up", "us", "use", "used", "very", "via", "was", "way", "we", "were", "what", "when", "where",
    "which", "while", "who", "whom", "why", "will", "with", "would", "yes", "yet", "you", "your", "yours",
];

pub fn is_stop(w: &str) -> bool { STOP.binary_search(&w).is_ok() }

/// The words of `text` as they are written (lowercased), in order, without filler words.
pub fn words(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<String>| {
        if !cur.is_empty() {
            let w = std::mem::take(cur);
            if w.chars().count() >= 2 && !is_stop(&w) { out.push(w); }
        }
    };
    for c in text.chars() {
        if c.is_alphanumeric() { for l in c.to_lowercase() { cur.push(l); } } else { flush(&mut cur, &mut out); }
    }
    flush(&mut cur, &mut out);
    out
}

/// The stemmed words of `text` (what an index and a query are made of).
pub fn terms(text: &str) -> Vec<String> { words(text).iter().map(|w| stem(w)).collect() }

/// The Porter stemmer (M. F. Porter, 1980) for English words of ASCII letters; anything else is kept as it is.
pub fn stem(word: &str) -> String {
    if word.len() <= 2 || !word.bytes().all(|b| b.is_ascii_lowercase()) { return word.to_string(); }
    let mut w: Vec<u8> = word.bytes().collect();
    step1a(&mut w); step1b(&mut w); step1c(&mut w); step2(&mut w); step3(&mut w); step4(&mut w); step5(&mut w);
    String::from_utf8(w).unwrap_or_else(|_| word.to_string())
}

fn cons(w: &[u8], i: usize) -> bool {
    match w[i] { b'a' | b'e' | b'i' | b'o' | b'u' => false, b'y' => i == 0 || !cons(w, i - 1), _ => true }
}
/// m: the number of vowel-consonant sequences in w[..len].
fn measure(w: &[u8], len: usize) -> usize {
    let (mut n, mut i) = (0, 0);
    while i < len && cons(w, i) { i += 1; }
    loop {
        while i < len && !cons(w, i) { i += 1; }
        if i >= len { return n; }
        while i < len && cons(w, i) { i += 1; }
        n += 1;
    }
}
fn has_vowel(w: &[u8], len: usize) -> bool { (0..len).any(|i| !cons(w, i)) }
fn double_cons(w: &[u8], len: usize) -> bool { len >= 2 && w[len - 1] == w[len - 2] && cons(w, len - 1) }
/// cvc, where the last c is not w, x or y.
fn cvc(w: &[u8], len: usize) -> bool {
    len >= 3 && cons(w, len - 1) && !cons(w, len - 2) && cons(w, len - 3) && !matches!(w[len - 1], b'w' | b'x' | b'y')
}
fn ends(w: &[u8], s: &str) -> bool { w.ends_with(s.as_bytes()) }
/// Replace the suffix `s` by `r` when the stem before it has a measure above `m`.
fn swap(w: &mut Vec<u8>, s: &str, r: &str, m: usize) -> bool {
    if !ends(w, s) { return false; }
    let stem = w.len() - s.len();
    if measure(w, stem) > m { w.truncate(stem); w.extend_from_slice(r.as_bytes()); }
    true
}
fn step1a(w: &mut Vec<u8>) {
    if ends(w, "sses") || ends(w, "ies") { w.truncate(w.len() - 2); } else if ends(w, "ss") { } else if ends(w, "s") { w.pop(); }
}
fn step1b(w: &mut Vec<u8>) {
    if ends(w, "eed") { if measure(w, w.len() - 3) > 0 { w.pop(); } return; }
    let cut = if ends(w, "ed") && has_vowel(w, w.len() - 2) { 2 } else if ends(w, "ing") && has_vowel(w, w.len() - 3) { 3 } else { return };
    w.truncate(w.len() - cut);
    if ends(w, "at") || ends(w, "bl") || ends(w, "iz") { w.push(b'e'); }
    else if double_cons(w, w.len()) && !matches!(w[w.len() - 1], b'l' | b's' | b'z') { w.pop(); }
    else if measure(w, w.len()) == 1 && cvc(w, w.len()) { w.push(b'e'); }
}
fn step1c(w: &mut [u8]) { let n = w.len(); if n > 1 && w[n - 1] == b'y' && has_vowel(w, n - 1) { w[n - 1] = b'i'; } }
fn step2(w: &mut Vec<u8>) {
    for (s, r) in [("ational", "ate"), ("tional", "tion"), ("enci", "ence"), ("anci", "ance"), ("izer", "ize"), ("abli", "able"), ("alli", "al"), ("entli", "ent"), ("eli", "e"), ("ousli", "ous"),
        ("ization", "ize"), ("ation", "ate"), ("ator", "ate"), ("alism", "al"), ("iveness", "ive"), ("fulness", "ful"), ("ousness", "ous"), ("aliti", "al"), ("iviti", "ive"), ("biliti", "ble")] {
        if swap(w, s, r, 0) { return; }
    }
}
fn step3(w: &mut Vec<u8>) {
    for (s, r) in [("icate", "ic"), ("ative", ""), ("alize", "al"), ("iciti", "ic"), ("ical", "ic"), ("ful", ""), ("ness", "")] { if swap(w, s, r, 0) { return; } }
}
fn step4(w: &mut Vec<u8>) {
    for s in ["al", "ance", "ence", "er", "ic", "able", "ible", "ant", "ement", "ment", "ent", "ion", "ou", "ism", "ate", "iti", "ous", "ive", "ize"] {
        if !ends(w, s) { continue; }
        let stem = w.len() - s.len();
        if s == "ion" && !(stem > 0 && matches!(w[stem - 1], b's' | b't')) { return; }
        if measure(w, stem) > 1 { w.truncate(stem); }
        return;
    }
}
fn step5(w: &mut Vec<u8>) {
    let n = w.len();
    if n > 1 && w[n - 1] == b'e' { let m = measure(w, n - 1); if m > 1 || (m == 1 && !cvc(w, n - 1)) { w.pop(); } }
    let n = w.len();
    if n > 1 && w[n - 1] == b'l' && double_cons(w, n) && measure(w, n) > 1 { w.pop(); }
}

/// The character trigrams of a word (padded, so short words have some): what a typo still shares with the word.
pub fn trigrams(word: &str) -> Vec<String> {
    let w: Vec<char> = format!("  {word} ").chars().collect();
    let mut out: Vec<String> = w.windows(3).map(|t| t.iter().collect()).collect();
    out.sort(); out.dedup();
    out
}
/// Dice similarity of two trigram sets (both sorted): 1 = the same word.
pub fn dice(a: &[String], b: &[String]) -> f32 {
    if a.is_empty() || b.is_empty() { return 0.0; }
    let (mut i, mut j, mut same) = (0, 0, 0);
    while i < a.len() && j < b.len() { match a[i].cmp(&b[j]) { std::cmp::Ordering::Equal => { same += 1; i += 1; j += 1; } std::cmp::Ordering::Less => i += 1, std::cmp::Ordering::Greater => j += 1 } }
    2.0 * same as f32 / (a.len() + b.len()) as f32
}

/// Edit distance with swapped neighbours counting as one edit (optimal string alignment): "wroktree" is one from
/// "worktree", where trigrams see half the word changed.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (n, m) = (a.len(), b.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() { row[0] = i; }
    for j in 0..=m { d[0][j] = j; }
    for i in 1..=n { for j in 1..=m {
        let cost = usize::from(a[i - 1] != b[j - 1]);
        d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
        if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] { d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1); }
    } }
    d[n][m]
}
/// How alike two words are, 0 to 1: the better of their trigram overlap and their edit distance.
pub fn likeness(a: &str, b: &str) -> f32 {
    let longest = a.chars().count().max(b.chars().count()).max(1);
    let by_edit = 1.0 - edit_distance(a, b) as f32 / longest as f32;
    dice(&trigrams(a), &trigrams(b)).max(by_edit)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_swapped_pair_of_letters_is_one_edit() {
        assert_eq!(edit_distance("wroktree", "worktree"), 1);
        assert_eq!(edit_distance("calender", "calendar"), 1);
        assert_eq!(edit_distance("", "abc"), 3);
        assert!(likeness("wroktre", "worktre") > 0.8 && likeness("worktre", "calendar") < 0.4);
    }
    #[test]
    fn the_forms_of_a_word_stem_to_one_term_as_porter_defines_them() {
        for (w, s) in [("caresses", "caress"), ("ponies", "poni"), ("cats", "cat"), ("feed", "feed"), ("agreed", "agre"), ("plastered", "plaster"), ("motoring", "motor"),
            ("hopping", "hop"), ("filing", "file"), ("happy", "happi"), ("relational", "relat"), ("conditional", "condit"), ("hopefulness", "hope"), ("generalization", "gener"),
            ("deploying", "deploi"), ("deployed", "deploi"), ("deploys", "deploi"), ("adjustment", "adjust"), ("controll", "control"), ("rate", "rate")] {
            assert_eq!(stem(w), s, "{w}");
        }
        assert_eq!(stem("日本語"), "日本語", "anything else is kept");
    }
    #[test]
    fn filler_words_go_and_the_rest_is_lowercased_and_stemmed() {
        assert!(STOP.windows(2).all(|p| p[0] < p[1]), "the stop list stays sorted (binary search)");
        assert_eq!(terms("How do we DEPLOY the hub to Production?"), ["deploi", "hub", "product"]);
        assert_eq!(words("v1.2 é-tude, x"), ["v1", "tude"], "one-letter pieces are dropped");
    }
    #[test]
    fn a_typo_still_shares_most_trigrams_with_the_word() {
        let (a, b, c) = (trigrams("worktree"), trigrams("wroktree"), trigrams("calendar"));
        assert!(dice(&a, &b) > 0.5 && dice(&a, &c) < 0.2 && (dice(&a, &a) - 1.0).abs() < 1e-6);
    }
}
