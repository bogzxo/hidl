//! SC3: Binary-search bisect driven by replay verification.
//!
//! Pinpoints the first commit where a recorded session stops satisfying an expectation
//! (e.g. `hidl bisect --replay combo.rec --expect "damage == 42"`).

/// Result of a replay bisect run (SC3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BisectOutcome {
    /// First commit (index, SHA) where the replay expectation failed.
    FirstBad { index: usize, commit: String },
    /// Every commit in the range satisfied the expectation.
    AllGood,
    /// Even the oldest commit failed the expectation.
    AlreadyBadAtStart { commit: String },
    /// No commits were supplied.
    Empty,
}

/// Stateful binary-search bisect session over an oldest-to-newest commit list.
#[derive(Clone, Debug)]
pub struct BisectSession {
    commits: Vec<String>,
    lo: usize,
    hi: usize,
}

impl BisectSession {
    /// Create a bisect session where `commits[0]` is oldest (known good) and
    /// `commits[len - 1]` is newest (suspected bad).
    pub fn new(commits: Vec<String>) -> Self {
        let hi = commits.len().saturating_sub(1);
        Self { commits, lo: 0, hi }
    }

    pub fn remaining(&self) -> usize {
        if self.commits.is_empty() || self.hi <= self.lo {
            0
        } else {
            self.hi - self.lo
        }
    }

    /// Next commit SHA to test, or `None` when narrowed to a single boundary.
    pub fn next_commit(&self) -> Option<(usize, &str)> {
        if self.commits.len() < 2 || self.hi - self.lo <= 1 {
            return None;
        }
        let mid = self.lo + (self.hi - self.lo) / 2;
        Some((mid, self.commits[mid].as_str()))
    }

    /// Record whether `index` passed (`good = true`) or failed (`good = false`).
    pub fn mark(&mut self, index: usize, good: bool) {
        if good {
            self.lo = index.max(self.lo);
        } else {
            self.hi = index.min(self.hi);
        }
    }

    pub fn first_bad(&self) -> Option<(usize, &str)> {
        self.commits.get(self.hi).map(|s| (self.hi, s.as_str()))
    }
}

/// Run a full replay bisect over `commits` (oldest first, newest last).
///
/// `evaluate(commit_sha)` returns `Ok(true)` if the replay meets the expectation
/// and `Ok(false)` if it regressed.
pub fn run_bisect(
    commits: &[String],
    evaluate: &mut dyn FnMut(&str) -> Result<bool, String>,
) -> Result<BisectOutcome, String> {
    if commits.is_empty() {
        return Ok(BisectOutcome::Empty);
    }
    if !evaluate(&commits[0])? {
        return Ok(BisectOutcome::AlreadyBadAtStart {
            commit: commits[0].clone(),
        });
    }
    if commits.len() == 1 || evaluate(&commits[commits.len() - 1])? {
        return Ok(BisectOutcome::AllGood);
    }

    let mut session = BisectSession::new(commits.to_vec());
    while let Some((idx, sha)) = session.next_commit() {
        let good = evaluate(sha)?;
        session.mark(idx, good);
    }
    Ok(match session.first_bad() {
        Some((index, sha)) => BisectOutcome::FirstBad {
            index,
            commit: sha.to_owned(),
        },
        None => BisectOutcome::AllGood,
    })
}
