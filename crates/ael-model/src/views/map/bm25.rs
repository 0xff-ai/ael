//! In-memory BM25 ranking over the words of prose and identifiers.

use std::cmp::Ordering;
use std::collections::BTreeSet;

/// Term-frequency saturation (`k1`) and document-length normalization (`b`), at their usual values.
const K1: f64 = 1.2;
const B: f64 = 0.75;

/// A searchable document. Each occurrence of a word counts `weight` times its term frequency.
pub(super) struct Document<K> {
    pub(super) key: K,
    pub(super) fields: Vec<(f64, String)>,
}

/// Rank `documents` against `query`, a set of stems from [`stems`], best first.
///
/// Documents that share no stem with the query are left out. Equal scores order by key, so the
/// result depends only on the input. Runs in one pass over the text and stores no index.
/// Also returns the query stems that occur in at least one document.
pub(super) fn rank<K: Ord>(
    documents: impl IntoIterator<Item = Document<K>>,
    query: &BTreeSet<String>,
) -> (Vec<(K, f64)>, BTreeSet<String>) {
    let mut candidates = Vec::new();
    let mut document_frequencies = vec![0_u32; query.len()];
    let mut documents_seen = 0.0;
    let mut total_length = 0.0;
    for document in documents {
        let mut length = 0.0;
        let mut term_frequencies = vec![0.0; query.len()];
        for (weight, text) in &document.fields {
            for stem in stems(text) {
                length += weight;
                if let Some(term) = query.iter().position(|term| *term == stem) {
                    term_frequencies[term] += weight;
                }
            }
        }
        documents_seen += 1.0;
        total_length += length;
        for (count, frequency) in document_frequencies.iter_mut().zip(&term_frequencies) {
            *count += u32::from(*frequency > 0.0);
        }
        if term_frequencies.iter().any(|frequency| *frequency > 0.0) {
            candidates.push((document.key, length, term_frequencies));
        }
    }
    if candidates.is_empty() || documents_seen == 0.0 || total_length <= 0.0 {
        return (Vec::new(), BTreeSet::new());
    }
    let mean_length = total_length / documents_seen;
    let mut ranked: Vec<(K, f64)> = candidates
        .into_iter()
        .map(|(key, length, term_frequencies)| {
            let saturation = K1 * (1.0 - B + B * length / mean_length);
            let score = document_frequencies
                .iter()
                .zip(term_frequencies)
                .map(|(&containing, frequency)| {
                    let containing = f64::from(containing);
                    let rarity =
                        (1.0 + (documents_seen - containing + 0.5) / (containing + 0.5)).ln();
                    rarity * frequency * (K1 + 1.0) / (frequency + saturation)
                })
                .sum();
            (key, score)
        })
        .collect();
    ranked.sort_by(
        |(a, a_score), (b, b_score)| match b_score.total_cmp(a_score) {
            Ordering::Equal => a.cmp(b),
            by_score => by_score,
        },
    );
    let found = query
        .iter()
        .zip(document_frequencies)
        .filter(|(_, containing)| *containing > 0)
        .map(|(stem, _)| stem.clone())
        .collect();
    (ranked, found)
}

/// The stem of each word in `text`: `readSnapshot`, `read_snapshot` and `src/read/snapshot.rs`
/// all contain `read` and `snapshot`.
pub(super) fn stems(text: &str) -> impl Iterator<Item = String> {
    text.split(|c: char| !c.is_alphanumeric())
        .flat_map(split_camel_case)
        .map(|word| stem(&word.to_lowercase()).to_owned())
}

/// Split at `aB` and before the last capital of an acronym (`HTTPServer` is `HTTP`, `Server`).
fn split_camel_case(word: &str) -> Vec<&str> {
    let chars: Vec<(usize, char)> = word.char_indices().collect();
    let mut parts = Vec::new();
    let mut start = 0;
    for (index, pair) in chars.windows(2).enumerate() {
        let [(_, previous), (at, current)] = [pair[0], pair[1]];
        let next_is_lowercase = chars.get(index + 2).is_some_and(|(_, c)| c.is_lowercase());
        if current.is_uppercase() && (!previous.is_uppercase() || next_is_lowercase) {
            parts.push(&word[start..at]);
            start = at;
        }
    }
    parts.push(&word[start..]);
    parts.retain(|part| !part.is_empty());
    parts
}

/// Strip a plural and then one common English suffix, keeping at least four letters, so that
/// `locks`, `locked` and `locking` share the stem `lock`.
fn stem(word: &str) -> &str {
    let singular = match word.strip_suffix('s') {
        Some(rest) if word.len() > 3 && !rest.ends_with(['s', 'u']) => rest,
        _ => word,
    };
    ["ing", "ed", "er", "ie", "e", "y"]
        .iter()
        .filter_map(|suffix| singular.strip_suffix(suffix))
        .find(|rest| rest.chars().count() >= 4)
        .unwrap_or(singular)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_or_zero_length_corpus_returns_no_matches_without_nan() {
        let query: BTreeSet<String> = stems("lock").collect();
        let (ranked, found) = rank(Vec::<Document<&str>>::new(), &query);
        assert!(ranked.is_empty() && found.is_empty());

        let zero_docs = vec![
            Document {
                key: "blank",
                fields: vec![(1.0, String::new()), (1.0, "---".into())],
            },
            Document {
                key: "zero_weight",
                fields: vec![(0.0, "lock".into())],
            },
        ];
        let (ranked, found) = rank(zero_docs, &query);
        assert!(ranked.is_empty() && found.is_empty());
    }
}
