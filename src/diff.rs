// src/diff.rs  – LCS-based line diff for adversarial compare view

#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Same(String),
    Removed(String), // in A, not in B
    Added(String),   // in B, not in A
}

/// Compute a line-level diff between two strings.
/// Falls back to "all changed" for very large files to avoid O(m*n) allocation.
pub fn diff(a: &str, b: &str) -> Vec<Line> {
    let la: Vec<&str> = a.lines().collect();
    let lb: Vec<&str> = b.lines().collect();
    let (m, n) = (la.len(), lb.len());

    if m * n > 60_000 {
        // Fast path for large files
        let mut out: Vec<Line> = la.iter().map(|l| Line::Removed(l.to_string())).collect();
        out.extend(lb.iter().map(|l| Line::Added(l.to_string())));
        return out;
    }

    // Build LCS table
    let mut dp = vec![vec![0u32; n + 1]; m + 1];
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            dp[i][j] = if la[i] == lb[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }

    let mut out = Vec::with_capacity(m + n);
    let (mut i, mut j) = (0, 0);
    while i < m && j < n {
        if la[i] == lb[j] {
            out.push(Line::Same(la[i].to_string()));
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            out.push(Line::Removed(la[i].to_string()));
            i += 1;
        } else {
            out.push(Line::Added(lb[j].to_string()));
            j += 1;
        }
    }
    while i < m {
        out.push(Line::Removed(la[i].to_string()));
        i += 1;
    }
    while j < n {
        out.push(Line::Added(lb[j].to_string()));
        j += 1;
    }
    out
}

/// Show left side (A): Same + Removed, placeholder for Added
pub fn render_left<'a>(diff: &'a [Line]) -> impl Iterator<Item = (&'a Line, bool)> {
    diff.iter().filter_map(|l| match l {
        Line::Added(_) => None,
        other => Some((other, matches!(other, Line::Removed(_)))),
    })
}

/// Show right side (B): Same + Added, placeholder for Removed
pub fn render_right<'a>(diff: &'a [Line]) -> impl Iterator<Item = (&'a Line, bool)> {
    diff.iter().filter_map(|l| match l {
        Line::Removed(_) => None,
        other => Some((other, matches!(other, Line::Added(_)))),
    })
}
