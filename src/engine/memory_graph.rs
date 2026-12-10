//! Pure-Rust Knowledge Memory Graph & Hybrid Retrieval Kernel (IAI Personal Memory Engine DNA).
//! CSR Graph (PageRank, clusters, shortest path), BM25 + RRF (K=60), and 256-bit BSC SimHash POPCNT.

use std::collections::VecDeque;
use rustc_hash::FxHashMap;

pub const BM25_K1: f64 = 1.2;
pub const BM25_B: f64 = 0.75;
pub const RRF_K: f64 = 60.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BscHypervec(pub [u64; 4]);

impl BscHypervec {
    pub fn from_text(text: &str) -> Self {
        let mut acc = [0i32; 256];
        for tok in text.split(|c: char| !c.is_alphanumeric()) {
            if tok.len() < 2 { continue; }
            accumulate_hash(&mut acc, fnv1a_bytes_lower(tok.as_bytes()), 3);
            if tok.len() >= 4 {
                for w in tok.as_bytes().windows(3) {
                    accumulate_hash(&mut acc, fnv1a_bytes_lower(w), 1);
                }
            }
        }
        let mut words = [0u64; 4];
        for (bit, &val) in acc.iter().enumerate() {
            if val >= 0 { words[bit >> 6] |= 1u64 << (bit & 63); }
        }
        Self(words)
    }

    #[inline]
    pub fn similarity(self, other: Self) -> f32 {
        let diff = (self.0[0] ^ other.0[0]).count_ones()
            + (self.0[1] ^ other.0[1]).count_ones()
            + (self.0[2] ^ other.0[2]).count_ones()
            + (self.0[3] ^ other.0[3]).count_ones();
        1.0 - (diff as f32 / 256.0)
    }
}

#[inline]
fn fnv1a_bytes_lower(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes { h ^= u64::from(b.to_ascii_lowercase()); h = h.wrapping_mul(0x1000_0000_01b3); }
    h
}

#[inline]
fn accumulate_hash(acc: &mut [i32; 256], mut seed: u64, weight: i32) {
    for chunk in 0..4 {
        seed ^= seed >> 12; seed ^= seed << 25; seed ^= seed >> 27;
        let bits = seed.wrapping_mul(0x2545_f491_4f6c_dd1d);
        let base = chunk * 64;
        for b in 0..64 {
            if (bits >> b) & 1 == 1 { acc[base + b] += weight; } else { acc[base + b] -= weight; }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct CsrKnowledgeGraph {
    pub n_nodes: usize,
    pub indptr: Vec<usize>,
    pub indices: Vec<usize>,
}

impl CsrKnowledgeGraph {
    pub fn from_edges(n_nodes: usize, edges: &[(usize, usize)], undirected: bool) -> Self {
        let mut deg = vec![0usize; n_nodes];
        for &(u, v) in edges {
            if u < n_nodes && v < n_nodes && u != v {
                deg[u] += 1;
                if undirected { deg[v] += 1; }
            }
        }
        let mut indptr = Vec::with_capacity(n_nodes + 1);
        let mut sum = 0usize;
        indptr.push(0);
        for &d in &deg { sum += d; indptr.push(sum); }
        let mut indices = vec![0usize; sum];
        let mut cursor = indptr[..n_nodes].to_vec();
        for &(u, v) in edges {
            if u < n_nodes && v < n_nodes && u != v {
                indices[cursor[u]] = v; cursor[u] += 1;
                if undirected { indices[cursor[v]] = u; cursor[v] += 1; }
            }
        }
        let mut clean_indptr = Vec::with_capacity(n_nodes + 1);
        let mut clean_indices = Vec::with_capacity(indices.len());
        clean_indptr.push(0);
        for u in 0..n_nodes {
            let slice = &mut indices[indptr[u]..indptr[u + 1]];
            slice.sort_unstable();
            let mut prev = usize::MAX;
            for &v in slice.iter() { if v != prev { clean_indices.push(v); prev = v; } }
            clean_indptr.push(clean_indices.len());
        }
        Self { n_nodes, indptr: clean_indptr, indices: clean_indices }
    }

    #[inline]
    pub fn neighbors(&self, u: usize) -> &[usize] {
        if u >= self.n_nodes { return &[]; }
        &self.indices[self.indptr[u]..self.indptr[u + 1]]
    }

    pub fn pagerank(&self, iters: usize) -> Vec<f32> {
        if self.n_nodes == 0 { return Vec::new(); }
        let (n, inv_n) = (self.n_nodes, 1.0 / self.n_nodes as f32);
        let (mut rank, mut next) = (vec![inv_n; n], vec![0.0_f32; n]);
        for _ in 0..iters.clamp(4, 40) {
            let mut sink = 0.0_f32;
            next.fill(0.15 * inv_n);
            for u in 0..n {
                let nbrs = self.neighbors(u);
                if nbrs.is_empty() { sink += rank[u]; }
                else {
                    let share = 0.85 * rank[u] / nbrs.len() as f32;
                    for &v in nbrs { next[v] += share; }
                }
            }
            if sink > 0.0 {
                let add = 0.85 * sink * inv_n;
                for r in &mut next { *r += add; }
            }
            std::mem::swap(&mut rank, &mut next);
        }
        rank
    }

    pub fn shortest_path(&self, src: usize, dst: usize) -> Option<Vec<usize>> {
        if src >= self.n_nodes || dst >= self.n_nodes { return None; }
        if src == dst { return Some(vec![src]); }
        let mut parent = vec![usize::MAX; self.n_nodes];
        let mut q = VecDeque::new();
        parent[src] = src; q.push_back(src);
        while let Some(u) = q.pop_front() {
            for &v in self.neighbors(u) {
                if parent[v] == usize::MAX {
                    parent[v] = u;
                    if v == dst {
                        let (mut path, mut cur) = (vec![dst], dst);
                        while cur != src { cur = parent[cur]; path.push(cur); }
                        path.reverse();
                        return Some(path);
                    }
                    q.push_back(v);
                }
            }
        }
        None
    }
}

#[inline]
pub fn bm25_score(tf: f64, df: f64, doc_len: f64, n_docs: f64, avg_len: f64) -> f64 {
    let idf = (1.0 + (n_docs - df + 0.5) / (df + 0.5)).ln();
    let denom = tf + BM25_K1 * (1.0 - BM25_B + BM25_B * doc_len / avg_len.max(1.0));
    idf * tf * (BM25_K1 + 1.0) / denom.max(1e-9)
}

pub fn rrf_merge(lanes: &[&[usize]], limit: usize) -> Vec<(usize, f64)> {
    let mut scores: FxHashMap<usize, f64> = FxHashMap::default();
    for lane in lanes {
        for (rank_zero, &doc_id) in lane.iter().enumerate() {
            *scores.entry(doc_id).or_insert(0.0) += 1.0 / (RRF_K + (rank_zero + 1) as f64);
        }
    }
    let mut out: Vec<(usize, f64)> = scores.into_iter().collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    out.truncate(limit);
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryTier {
    Episodic,   // Daily notes, journals, meetings
    Procedural, // Tasks, checklists, workflows, code/formulas
    Semantic,   // Evergreen concepts, lectures, books
}

impl MemoryTier {
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Episodic => "Episodic",
            Self::Procedural => "Procedural",
            Self::Semantic => "Semantic",
        }
    }

    pub fn classify(title: &str, body: &str) -> Self {
        let lt = title.to_ascii_lowercase();
        if lt.starts_with("daily") || lt.contains("journal") || lt.contains("meeting") || lt.contains("log") {
            Self::Episodic
        } else if body.contains("- [ ]") || body.contains("```") || lt.contains("task") || lt.contains("workflow") {
            Self::Procedural
        } else {
            Self::Semantic
        }
    }
}

/// Hybrid BM25 + 256-bit BSC SimHash ranking fused via Reciprocal Rank Fusion (`RRF_K = 60.0`).
pub fn hybrid_search_notes(notes: &[(&str, &str)], query: &str, limit: usize) -> Vec<(usize, f64)> {
    let q_terms: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| s.len() >= 2)
        .map(|s| s.to_ascii_lowercase())
        .collect();
    if q_terms.is_empty() || notes.is_empty() {
        return Vec::new();
    }
    let n_docs = notes.len() as f64;
    let avg_len = (notes
        .iter()
        .map(|(t, b)| t.split_whitespace().count() + b.split_whitespace().count())
        .sum::<usize>() as f64
        / n_docs)
        .max(1.0);
    #[inline]
    fn count_ascii_icase(haystack: &str, needle_lower: &[u8]) -> usize {
        let hb = haystack.as_bytes();
        let n = needle_lower.len();
        if n == 0 || hb.len() < n {
            return 0;
        }
        let first = needle_lower[0];
        let mut count = 0usize;
        let mut i = 0usize;
        let end = hb.len() - n;
        while i <= end {
            if hb[i].to_ascii_lowercase() == first
                && hb[i..i + n].iter().zip(needle_lower).all(|(&a, &b)| a.to_ascii_lowercase() == b)
            {
                count += 1;
                i += n;
            } else {
                i += 1;
            }
        }
        count
    }

    // Single-pass zero-allocation DF + TF accumulation (0 per-document lowercase String allocations)
    let mut dfs = vec![0.0_f64; q_terms.len()];
    let mut doc_tfs: Vec<(usize, f64, Vec<f64>)> = Vec::with_capacity(notes.len());
    for (idx, &(title, body)) in notes.iter().enumerate() {
        let mut tfs = vec![0.0_f64; q_terms.len()];
        let mut any = false;
        for (ti, term) in q_terms.iter().enumerate() {
            let nb = term.as_bytes();
            let tc = count_ascii_icase(title, nb);
            let bc = count_ascii_icase(body, nb);
            if tc > 0 || bc > 0 {
                dfs[ti] += 1.0;
                tfs[ti] = tc as f64 * 3.0 + bc as f64;
                any = true;
            }
        }
        if any {
            let doc_len = (title.split_whitespace().count() + body.split_whitespace().count()).max(1) as f64;
            doc_tfs.push((idx, doc_len, tfs));
        }
    }
    let mut bm25_hits: Vec<(usize, f64)> = Vec::with_capacity(doc_tfs.len());
    for (idx, doc_len, tfs) in doc_tfs {
        let mut sc = 0.0;
        for (ti, &tf) in tfs.iter().enumerate() {
            if tf > 0.0 {
                sc += bm25_score(tf, dfs[ti], doc_len, n_docs, avg_len);
            }
        }
        if sc > 0.0 {
            bm25_hits.push((idx, sc));
        }
    }
    bm25_hits.sort_by(|a, b| b.1.total_cmp(&a.1));
    let lane_bm25: Vec<usize> = bm25_hits.iter().map(|&(i, _)| i).collect();

    let q_hv = BscHypervec::from_text(query);
    let mut sem_hits: Vec<(usize, f32)> = notes
        .iter()
        .enumerate()
        .map(|(i, (t, b))| {
            let mut combined = String::with_capacity(t.len() + 1 + b.len().min(512));
            combined.push_str(t);
            combined.push(' ');
            combined.push_str(safe_utf8_prefix(b, 512));
            (i, q_hv.similarity(BscHypervec::from_text(&combined)))
        })
        .filter(|&(_, s)| s >= 0.56)
        .collect();
    sem_hits.sort_by(|a, b| b.1.total_cmp(&a.1));
    let lane_sem: Vec<usize> = sem_hits.iter().take(limit * 2).map(|&(i, _)| i).collect();

    rrf_merge(&[&lane_bm25, &lane_sem], limit)
}

/// Safe UTF-8 prefix slice up to `max_bytes` (works on every Rust edition/MSRV).
#[inline]
pub fn safe_utf8_prefix(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes { return s; }
    let mut idx = max_bytes;
    while idx > 0 && !s.is_char_boundary(idx) { idx -= 1; }
    &s[..idx]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn csr_and_bsc_memory_kernel() {
        let g = CsrKnowledgeGraph::from_edges(4, &[(0, 1), (1, 2), (2, 3), (0, 2)], true);
        assert_eq!(g.shortest_path(0, 3), Some(vec![0, 2, 3]));
        let a = BscHypervec::from_text("Thermodynamics enthalpy entropy Gibbs free energy");
        let b = BscHypervec::from_text("Gibbs free energy and entropy in chemistry thermodynamics");
        let c = BscHypervec::from_text("Beethoven piano sonata harmony counterpoint");
        assert!(a.similarity(b) > a.similarity(c));
    }
}
