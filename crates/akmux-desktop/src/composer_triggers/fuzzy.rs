//! Word/segment-aware subsequence fuzzy scorer for Composer triggers (`/`, `$`, `@`, `#`).

/// Scores `query` against `candidate` supporting exact, prefix, word-boundary substring,
/// multi-token (`"grill docs"`), and ordered subsequence (`"grildocs"` -> `"grill-with-docs"`) matches.
pub fn fuzzy_match_score(candidate: &str, query: &str) -> Option<i32>
{
    let q_trim = query.trim();
    if q_trim.is_empty() {
        return Some(100);
    }
    let cand = candidate.to_ascii_lowercase();
    let q = q_trim.to_ascii_lowercase();
    if cand == q {
        return Some(1000);
    }
    if cand.starts_with(&q) {
        return Some(860 - (cand.chars().count().saturating_sub(q.chars().count()) as i32).min(60));
    }
    if let Some(pos) = cand.find(&q) {
        let on_boundary = pos == 0 || cand[..pos].chars().next_back().is_some_and(is_segment_sep);
        let base = if on_boundary { 740 } else { 580 };
        return Some(base - (pos as i32).min(40));
    }

    // Multi-token query (`"grill docs"`, `"code-rev"`): every token must match in candidate.
    let tokens: Vec<&str> = q
        .split(|c: char| c.is_whitespace() || matches!(c, '-' | '_' | '/' | ':'))
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.len() > 1 {
        let mut total = 0i32;
        for tok in &tokens {
            total += subsequence_align_score(&cand, tok)?;
        }
        return Some(320 + (total / tokens.len() as i32).min(360));
    }

    subsequence_align_score(&cand, &q).map(|s| 240 + s.min(420))
}

fn is_segment_sep(c: char) -> bool
{
    c.is_whitespace() || matches!(c, '-' | '_' | '/' | ':' | '.' | '\\')
}

/// Optimal ordered subsequence alignment rewarding segment starts (`grill-with-docs` -> `g`, `w`, `d`)
/// and consecutive character runs (`gril` + `docs`) while penalizing scattered gaps.
fn subsequence_align_score(cand: &str, query: &str) -> Option<i32>
{
    let q_chars: Vec<char> = query.chars().collect();
    let c_chars: Vec<char> = cand.chars().collect();
    let (qn, cn) = (q_chars.len(), c_chars.len());
    if qn == 0 || qn > cn || qn > 64 {
        return None;
    }
    let mut qi = 0usize;
    for &ch in &c_chars {
        if ch == q_chars[qi] {
            qi += 1;
            if qi == qn {
                break;
            }
        }
    }
    if qi < qn {
        return None;
    }

    let c_cap = cn.min(180);
    const NEG_INF: i32 = -1_000_000;
    let mut prev = vec![NEG_INF; c_cap];
    let mut curr = vec![NEG_INF; c_cap];

    for (j, &ch) in c_chars.iter().take(c_cap).enumerate() {
        if ch == q_chars[0] {
            let boundary = j == 0 || is_segment_sep(c_chars[j - 1]);
            prev[j] = if j == 0 {
                40
            } else if boundary {
                32
            } else {
                12 - (j as i32).min(10)
            };
        }
    }

    for &qc in q_chars.iter().skip(1) {
        curr.fill(NEG_INF);
        let mut best_prior = NEG_INF;
        let mut best_prior_idx = 0usize;
        for (j, &cc) in c_chars.iter().take(c_cap).enumerate() {
            if j > 0 && prev[j - 1] > best_prior {
                best_prior = prev[j - 1];
                best_prior_idx = j - 1;
            }
            if cc != qc {
                continue;
            }
            let boundary = is_segment_sep(c_chars[j.saturating_sub(1)]);
            let mut best_here = NEG_INF;
            if j > 0 && prev[j - 1] > NEG_INF / 2 {
                best_here = best_here.max(prev[j - 1] + 24 + if boundary { 8 } else { 0 });
            }
            if best_prior > NEG_INF / 2 {
                let gap = (j - best_prior_idx - 1) as i32;
                let bonus = if boundary { 22 } else { 4 };
                best_here = best_here.max(best_prior + bonus - gap.min(14));
            }
            curr[j] = best_here;
        }
        std::mem::swap(&mut prev, &mut curr);
    }

    let best = prev.into_iter().max().unwrap_or(NEG_INF);
    (best > NEG_INF / 2).then_some(best.max(1))
}
