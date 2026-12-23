//! What is wrong with a patch, said so that it can be repaired: the path of
//! the field, the problem, and what is allowed there.

use serde::Serialize;

/// One problem of a patch.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Issue {
    /// The JSON path of the field, as `instrument.voice_nodes[1].params.cutoff_hz`.
    pub path: String,
    /// What is wrong.
    pub problem: String,
    /// The range or the values that are allowed there, when there are any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed: Option<String>,
}

impl std::fmt::Display for Issue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path, self.problem)?;
        if let Some(a) = &self.allowed {
            write!(f, " (allowed: {a})")?;
        }
        Ok(())
    }
}

/// A patch that was refused, with every problem found (at most
/// [`Rejected::MOST`]), before any audio was computed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Rejected {
    /// The problems; never empty.
    pub issues: Vec<Issue>,
}

impl Rejected {
    /// The most problems one refusal lists.
    pub const MOST: usize = 12;

    /// A refusal with one problem.
    pub fn one(path: impl Into<String>, problem: impl Into<String>) -> Self {
        Rejected {
            issues: vec![Issue {
                path: path.into(),
                problem: problem.into(),
                allowed: None,
            }],
        }
    }
}

impl std::fmt::Display for Rejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, x) in self.issues.iter().enumerate() {
            if i > 0 {
                f.write_str("; ")?;
            }
            x.fmt(f)?;
        }
        Ok(())
    }
}

impl std::error::Error for Rejected {}

/// Collects problems while a patch is read.
#[derive(Default)]
pub(crate) struct Issues(pub Vec<Issue>);

impl Issues {
    pub fn add(&mut self, path: impl Into<String>, problem: impl Into<String>) {
        self.push(path.into(), problem.into(), None);
    }

    pub fn allowed(
        &mut self,
        path: impl Into<String>,
        problem: impl Into<String>,
        allowed: impl Into<String>,
    ) {
        self.push(path.into(), problem.into(), Some(allowed.into()));
    }

    fn push(&mut self, path: String, problem: String, allowed: Option<String>) {
        if self.0.len() < Rejected::MOST {
            self.0.push(Issue {
                path,
                problem,
                allowed,
            });
        }
    }

    /// A number that must be finite and in a range.
    pub fn range(&mut self, path: impl Into<String>, x: f64, min: f64, max: f64) -> bool {
        let ok = x.is_finite() && x >= min && x <= max;
        if !ok {
            self.allowed(
                path,
                format!("{x} is out of range"),
                format!("{min} to {max}"),
            );
        }
        ok
    }

    pub fn finish(self) -> Result<(), Rejected> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(Rejected { issues: self.0 })
        }
    }
}

/// The name closest to `x`, for "did you mean".
pub(crate) fn closest<'a>(x: &str, names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let dist = |a: &str, b: &str| {
        let b: Vec<char> = b.chars().collect();
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, ca) in a.chars().enumerate() {
            let mut prev = row[0];
            row[0] = i + 1;
            for (j, cb) in b.iter().enumerate() {
                let next = (prev + usize::from(ca != *cb))
                    .min(row[j] + 1)
                    .min(row[j + 1] + 1);
                prev = row[j + 1];
                row[j + 1] = next;
            }
        }
        row[b.len()]
    };
    names
        .into_iter()
        .map(|n| {
            let d = if n.starts_with(x) || x.starts_with(n) {
                1
            } else {
                dist(x, n)
            };
            (d, n)
        })
        .filter(|(d, n)| *d <= (n.len() / 3).max(2))
        .min_by_key(|(d, _)| *d)
        .map(|(_, n)| n)
}
