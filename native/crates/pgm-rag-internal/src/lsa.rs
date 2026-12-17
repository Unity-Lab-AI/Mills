//! Latent semantic analysis: the meaning half of the lookup, learned from the notes themselves, no model. The
//! documents × terms TF-IDF matrix is reduced to its `k` strongest directions (a truncated SVD, by the randomized range
//! finder of Halko, Martinsson & Tropp with power iterations, then a Jacobi eigen-decomposition of the small matrix).
//! Words that keep appearing together end up near each other, so a question finds a note that says the same thing in
//! other words. Deterministic: the random start is a fixed-seed xorshift.

/// A sparse documents × terms matrix: one row of (term, weight) per document.
pub struct Sparse { pub rows: Vec<Vec<(u32, f32)>>, pub cols: usize }

pub struct Lsa {
    /// terms × k, row-major: how a term maps into the latent space (V_k)
    term_proj: Vec<f32>,
    pub k: usize,
    /// each document in the latent space, unit length (zero when the document has no indexed term)
    pub docs: Vec<Vec<f32>>,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0 }
}

/// dense n × l, row-major
struct Dense { r: usize, c: usize, v: Vec<f32> }
impl Dense {
    fn zeros(r: usize, c: usize) -> Dense { Dense { r, c, v: vec![0.0; r * c] } }
    fn row(&self, i: usize) -> &[f32] { &self.v[i * self.c..(i + 1) * self.c] }
    fn row_mut(&mut self, i: usize) -> &mut [f32] { let c = self.c; &mut self.v[i * c..(i + 1) * c] }
}
/// A · M (n × l), M is cols × l
fn mul(a: &Sparse, m: &Dense) -> Dense {
    let mut out = Dense::zeros(a.rows.len(), m.c);
    for (i, row) in a.rows.iter().enumerate() {
        let o = out.row_mut(i);
        for &(t, w) in row { for (x, y) in o.iter_mut().zip(m.row(t as usize)) { *x += w * y; } }
    }
    out
}
/// Aᵀ · M (cols × l), M is n × l
fn mul_t(a: &Sparse, m: &Dense) -> Dense {
    let mut out = Dense::zeros(a.cols, m.c);
    for (i, row) in a.rows.iter().enumerate() {
        let mi = m.row(i).to_vec();
        for &(t, w) in row { for (x, y) in out.row_mut(t as usize).iter_mut().zip(&mi) { *x += w * y; } }
    }
    out
}
/// Orthonormal columns (modified Gram-Schmidt); a column that vanishes is dropped. Returns the kept column count.
fn orthonormalize(m: &mut Dense) -> usize {
    let (r, c) = (m.r, m.c);
    let mut keep: Vec<usize> = vec![];
    for j in 0..c {
        for &p in &keep {
            let dot: f32 = (0..r).map(|i| m.v[i * c + j] * m.v[i * c + p]).sum();
            for i in 0..r { m.v[i * c + j] -= dot * m.v[i * c + p]; }
        }
        let norm: f32 = (0..r).map(|i| m.v[i * c + j] * m.v[i * c + j]).sum::<f32>().sqrt();
        if norm > 1e-6 { for i in 0..r { m.v[i * c + j] /= norm; } keep.push(j); }
    }
    // compact to the kept columns
    let mut out = Dense::zeros(r, keep.len());
    for i in 0..r { for (nj, &j) in keep.iter().enumerate() { out.v[i * keep.len() + nj] = m.v[i * c + j]; } }
    *m = out;
    keep.len()
}
/// Eigen-decomposition of a small symmetric matrix (l × l, row-major) by cyclic Jacobi rotations: (values, vectors as columns).
fn jacobi(mut a: Vec<f64>, l: usize) -> (Vec<f64>, Vec<f64>) {
    let mut v = vec![0.0; l * l];
    for i in 0..l { v[i * l + i] = 1.0; }
    for _sweep in 0..60 {
        let off: f64 = (0..l).flat_map(|i| (0..l).filter(move |&j| j != i).map(move |j| (i, j))).map(|(i, j)| a[i * l + j] * a[i * l + j]).sum();
        if off < 1e-18 { break; }
        for p in 0..l { for q in p + 1..l {
            let apq = a[p * l + q];
            if apq.abs() < 1e-14 { continue; }
            // the rotation that zeroes a[p][q] (Numerical Recipes' form: A' = Pᵀ A P)
            let theta = (a[q * l + q] - a[p * l + p]) / (2.0 * apq);
            let t = if theta == 0.0 { 1.0 } else { theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt()) };
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            for k in 0..l {
                let (akp, akq) = (a[k * l + p], a[k * l + q]);
                a[k * l + p] = c * akp - s * akq; a[k * l + q] = s * akp + c * akq;
            }
            for k in 0..l {
                let (apk, aqk) = (a[p * l + k], a[q * l + k]);
                a[p * l + k] = c * apk - s * aqk; a[q * l + k] = s * apk + c * aqk;
            }
            for k in 0..l {
                let (vkp, vkq) = (v[k * l + p], v[k * l + q]);
                v[k * l + p] = c * vkp - s * vkq; v[k * l + q] = s * vkp + c * vkq;
            }
        } }
    }
    ((0..l).map(|i| a[i * l + i]).collect(), v)
}
fn unit(mut x: Vec<f32>) -> Vec<f32> { let n: f32 = x.iter().map(|y| y * y).sum::<f32>().sqrt(); if n > 1e-9 { for y in &mut x { *y /= n; } } x }

impl Lsa {
    /// The `k`-dimensional analysis of `a`; None when there is too little to analyse (fewer than 3 documents or terms).
    pub fn fit(a: &Sparse, k: usize) -> Option<Lsa> {
        let n = a.rows.len();
        if n < 3 || a.cols < 3 { return None; }
        let k = k.min(n - 1).min(a.cols - 1).max(1);
        let l = (k + 10).min(n).min(a.cols);
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let mut omega = Dense::zeros(a.cols, l);
        for x in omega.v.iter_mut() { *x = rng.next(); }
        let mut y = mul(a, &omega);
        for _ in 0..2 { orthonormalize(&mut y); let mut z = mul_t(a, &y); orthonormalize(&mut z); y = mul(a, &z); }
        let l = orthonormalize(&mut y);
        if l == 0 { return None; }
        let z = mul_t(a, &y); // cols × l = Bᵀ
        let mut c = vec![0.0f64; l * l];
        for t in 0..a.cols { let zr = z.row(t); for i in 0..l { if zr[i] == 0.0 { continue; } for j in 0..l { c[i * l + j] += (zr[i] * zr[j]) as f64; } } }
        let (vals, vecs) = jacobi(c, l);
        let mut order: Vec<usize> = (0..l).filter(|&i| vals[i] > 1e-9).collect();
        order.sort_by(|&i, &j| vals[j].total_cmp(&vals[i]));
        order.truncate(k);
        let k = order.len();
        if k == 0 { return None; }
        // V_k = Z · W_k / σ
        let mut term_proj = vec![0.0f32; a.cols * k];
        for t in 0..a.cols {
            let zr = z.row(t);
            for (j, &e) in order.iter().enumerate() {
                let sigma = vals[e].sqrt() as f32;
                let s: f32 = (0..l).map(|i| zr[i] * vecs[i * l + e] as f32).sum();
                term_proj[t * k + j] = s / sigma;
            }
        }
        let mut lsa = Lsa { term_proj, k, docs: vec![] };
        lsa.docs = a.rows.iter().map(|r| lsa.fold(r)).collect();
        Some(lsa)
    }
    /// A weighted term vector (a query or a document) in the latent space, unit length.
    pub fn fold(&self, terms: &[(u32, f32)]) -> Vec<f32> {
        let mut out = vec![0.0f32; self.k];
        for &(t, w) in terms {
            let t = t as usize;
            if (t + 1) * self.k > self.term_proj.len() { continue; }
            for (o, p) in out.iter_mut().zip(&self.term_proj[t * self.k..(t + 1) * self.k]) { *o += w * p; }
        }
        unit(out)
    }
}
pub fn cosine(a: &[f32], b: &[f32]) -> f32 { a.iter().zip(b).map(|(x, y)| x * y).sum() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jacobi_finds_the_eigenvalues_of_a_symmetric_matrix() {
        let (vals, _) = jacobi(vec![2.0, 1.0, 0.0, 1.0, 2.0, 0.0, 0.0, 0.0, 5.0], 3);
        let mut v = vals.clone(); v.sort_by(|a, b| a.total_cmp(b));
        assert!((v[0] - 1.0).abs() < 1e-9 && (v[1] - 3.0).abs() < 1e-9 && (v[2] - 5.0).abs() < 1e-9, "{vals:?}");
    }
    #[test]
    fn terms_that_appear_together_bring_their_documents_together() {
        // terms: 0 release 1 deploy 2 production 3 calendar 4 meeting 5 agenda 6 ship
        let rows = vec![
            vec![(0, 1.0), (1, 1.0), (2, 1.0)], vec![(1, 1.0), (2, 1.0), (6, 1.0)], vec![(0, 1.0), (6, 1.0), (2, 1.0)],
            vec![(3, 1.0), (4, 1.0), (5, 1.0)], vec![(4, 1.0), (5, 1.0)], vec![(3, 1.0), (4, 1.0)],
        ];
        let lsa = Lsa::fit(&Sparse { rows, cols: 7 }, 2).expect("fits");
        // "ship" alone shares no word with document 0, yet lands near it, and far from the meeting notes
        let q = lsa.fold(&[(6, 1.0)]);
        assert!(cosine(&q, &lsa.docs[0]) > 0.8, "{}", cosine(&q, &lsa.docs[0]));
        assert!(cosine(&q, &lsa.docs[3]) < 0.3, "{}", cosine(&q, &lsa.docs[3]));
    }
}
