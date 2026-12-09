//! Pure-Rust hybrid lexical (`Okapi BM25`) + subword dense vector (`256-dim i8` signed feature
//! hashing) + Reciprocal Rank Fusion (`RRF`) scorer for chunked repository memories.

use std::collections::HashMap;

/// Dimensionality of the `i8`-quantized L2-normalized feature-hashed vector (`256 B` per chunk).
pub const VECTOR_DIM: usize = 256;
const BM25_K1: f64 = 1.2;
const BM25_B: f64 = 0.75;
const RRF_K: f64 = 60.0;

/// Tokenizes identifier-rich code/prose text into normalized stems (splitting `camelCase` and `snake_case`).
#[must_use]
pub fn tokenize(text: &str) -> Vec<String> {
    let mut raw = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            let is_upper = ch.is_uppercase();
            if is_upper && prev_lower && cur.len() >= 2 {
                push_stem(&mut raw, &cur);
                cur.clear();
            }
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
            prev_lower = ch.is_lowercase();
        } else {
            if !cur.is_empty() {
                push_stem(&mut raw, &cur);
                cur.clear();
            }
            prev_lower = false;
        }
    }
    if !cur.is_empty() {
        push_stem(&mut raw, &cur);
    }
    // Preserve full snake/kebab compound identifiers alongside split parts for exact symbol hits.
    for word in text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-') {
        if (word.contains('_') || word.contains('-')) && word.len() >= 3 {
            raw.push(word.to_lowercase());
        }
    }
    raw
}

fn push_stem(out: &mut Vec<String>, token: &str) {
    if token.len() < 2 || is_stopword(token) {
        return;
    }
    out.push(stem(token).to_owned());
}

fn stem(w: &str) -> &str {
    if w.len() <= 4 {
        return w;
    }
    for suffix in [
        "ation", "tions", "tion", "ments", "ment", "ing", "ies", "ed", "es", "ly", "s",
    ] {
        if let Some(root) = w.strip_suffix(suffix)
            && root.len() >= 3
        {
            return root;
        }
    }
    w
}

fn is_stopword(w: &str) -> bool {
    matches!(
        w,
        "the" | "and" | "for" | "with" | "that" | "this" | "from" | "are" | "was" | "into" | "when"
    )
}

fn fnv1a(seed: u64, bytes: &[u8]) -> u64 {
    let mut h = seed;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn accumulate_feature(acc: &mut [f32; VECTOR_DIM], feature: &[u8], weight: f32) {
    let h1 = fnv1a(0xcbf2_9ce4_8422_2325, feature);
    let h2 = fnv1a(0x8422_2325_cbf2_9ce4, feature);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "VECTOR_DIM is 256, so masking with 0xff fits in usize"
    )]
    let idx = (h1 as usize) & (VECTOR_DIM - 1);
    let sign = if (h2 & 1) == 0 { 1.0 } else { -1.0 };
    acc[idx] += sign * weight;
}

/// Encodes `(topic, kind, fact, citations)` into an L2-normalized `256`-dim `i8` vector (`[-127, 127]`)
/// combining stemmed unigrams, word bigrams, and character 3/4-grams (Weinberger feature hashing).
#[must_use]
pub fn embed_chunk(topic: &str, kind: &str, fact: &str, citations: &[String]) -> Vec<i8> {
    let mut acc = [0.0_f32; VECTOR_DIM];
    for (segment, weight) in [(topic, 2.2_f32), (kind, 1.4), (fact, 1.0)] {
        add_text_features(&mut acc, segment, weight);
    }
    for cite in citations {
        add_text_features(&mut acc, cite, 1.5);
    }
    quantize_l2(&acc)
}

/// Encodes a search query into the same `256`-dim `i8` vector space.
#[must_use]
pub fn embed_query(query: &str) -> Vec<i8> {
    let mut acc = [0.0_f32; VECTOR_DIM];
    add_text_features(&mut acc, query, 1.0);
    quantize_l2(&acc)
}

fn add_text_features(acc: &mut [f32; VECTOR_DIM], text: &str, weight: f32) {
    let tokens = tokenize(text);
    for (i, tok) in tokens.iter().enumerate() {
        accumulate_feature(acc, tok.as_bytes(), weight * 1.5);
        if let Some(next) = tokens.get(i + 1) {
            let bigram = format!("{tok} {next}");
            accumulate_feature(acc, bigram.as_bytes(), weight * 1.2);
        }
        let framed = format!("#{tok}#");
        let bytes = framed.as_bytes();
        for n in [3usize, 4] {
            if bytes.len() >= n {
                for win in bytes.windows(n) {
                    accumulate_feature(acc, win, weight * 0.6);
                }
            }
        }
    }
}

fn quantize_l2(acc: &[f32; VECTOR_DIM]) -> Vec<i8> {
    let norm = acc.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm <= f32::EPSILON {
        return vec![0; VECTOR_DIM];
    }
    let scale = 127.0 / norm;
    acc.iter()
        .map(|&v| {
            let scaled = (v * scale).round().clamp(-127.0, 127.0);
            #[expect(
                clippy::cast_possible_truncation,
                reason = "clamped to [-127.0, 127.0] before i8 conversion"
            )]
            let q = scaled as i8;
            q
        })
        .collect()
}

/// Cosine similarity in `[-1.0, 1.0]` between two L2-normalized `i8` vectors.
#[must_use]
pub fn cosine_i8(a: &[i8], b: &[i8]) -> f64 {
    if a.len() != VECTOR_DIM || b.len() != VECTOR_DIM {
        return 0.0;
    }
    let mut dot = 0_i32;
    let mut na = 0_i32;
    let mut nb = 0_i32;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let (xi, yi) = (i32::from(x), i32::from(y));
        dot += xi * yi;
        na += xi * xi;
        nb += yi * yi;
    }
    if na == 0 || nb == 0 {
        return 0.0;
    }
    f64::from(dot) / (f64::from(na).sqrt() * f64::from(nb).sqrt())
}

pub struct IndexedDoc<'a> {
    pub index: usize,
    pub tokens: Vec<String>,
    pub vector: &'a [i8],
    pub path_boost: bool,
    pub updated_at: u64,
}

/// Ranks `docs` against `query` using Okapi BM25 + 256-dim cosine similarity fused via RRF.
#[must_use]
pub fn hybrid_rank(query: &str, docs: &[IndexedDoc<'_>]) -> Vec<(usize, f64)> {
    if docs.is_empty() {
        return Vec::new();
    }
    let q_tokens = tokenize(query);
    let q_vec = embed_query(query);
    let n_docs = docs.len();
    #[expect(clippy::cast_precision_loss, reason = "chunk counts stay <= 512")]
    let avg_dl = docs.iter().map(|d| d.tokens.len()).sum::<usize>().max(1) as f64 / (n_docs as f64);

    let mut df: HashMap<&str, usize> = HashMap::new();
    for q in &q_tokens {
        let count = docs
            .iter()
            .filter(|d| d.tokens.iter().any(|t| t == q))
            .count();
        df.insert(q.as_str(), count);
    }

    let mut bm25_scores: Vec<(usize, f64)> = docs
        .iter()
        .map(|doc| {
            #[expect(
                clippy::cast_precision_loss,
                reason = "token counts per chunk are small"
            )]
            let dl = doc.tokens.len() as f64;
            let mut score = 0.0;
            for q in &q_tokens {
                #[expect(clippy::cast_precision_loss, reason = "term frequencies are small")]
                let tf = doc.tokens.iter().filter(|t| *t == q).count() as f64;
                if tf == 0.0 {
                    continue;
                }
                #[expect(clippy::cast_precision_loss, reason = "doc count <= 512")]
                let df_q = *df.get(q.as_str()).unwrap_or(&0) as f64;
                #[expect(clippy::cast_precision_loss, reason = "doc count <= 512")]
                let idf = (((n_docs as f64) - df_q + 0.5) / (df_q + 0.5) + 1.0).ln();
                let denom = tf + BM25_K1 * (1.0 - BM25_B + BM25_B * (dl / avg_dl));
                score += idf * (tf * (BM25_K1 + 1.0)) / denom;
            }
            (doc.index, score)
        })
        .collect();
    bm25_scores.sort_by(|a, b| b.1.total_cmp(&a.1));

    let mut vec_scores: Vec<(usize, f64)> = docs
        .iter()
        .map(|doc| (doc.index, cosine_i8(&q_vec, doc.vector)))
        .collect();
    vec_scores.sort_by(|a, b| b.1.total_cmp(&a.1));

    let mut bm25_rank = HashMap::with_capacity(n_docs);
    for (r, &(idx, s)) in bm25_scores.iter().enumerate() {
        if s > 0.0 {
            bm25_rank.insert(idx, r + 1);
        }
    }
    let mut vec_rank = HashMap::with_capacity(n_docs);
    for (r, &(idx, s)) in vec_scores.iter().enumerate() {
        if s > 0.08 {
            vec_rank.insert(idx, r + 1);
        }
    }

    let mut fused: Vec<(usize, f64, u64)> = docs
        .iter()
        .filter_map(|doc| {
            let mut rrf = 0.0;
            if let Some(&r) = bm25_rank.get(&doc.index) {
                #[expect(clippy::cast_precision_loss, reason = "rank <= 512")]
                {
                    rrf += 1.0 / (RRF_K + (r as f64));
                }
            }
            if let Some(&r) = vec_rank.get(&doc.index) {
                #[expect(clippy::cast_precision_loss, reason = "rank <= 512")]
                {
                    rrf += 1.0 / (RRF_K + (r as f64));
                }
            }
            if doc.path_boost {
                rrf += 0.008;
            }
            (rrf > 0.0).then_some((doc.index, rrf, doc.updated_at))
        })
        .collect();

    fused.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| b.2.cmp(&a.2)));
    fused
        .into_iter()
        .map(|(idx, score, _)| (idx, score))
        .collect()
}
