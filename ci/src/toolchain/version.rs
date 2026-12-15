use std::{fmt, str::FromStr};

/// A compiler version. Swift, for example, reports 6.4 for the 6.4.0 release.
#[derive(Clone, Debug, Eq)]
pub struct Version(Vec<u32>);

fn components(text: &str) -> Result<Vec<u32>, String> {
    text.split('.')
        .map(|part| {
            if !part.is_empty()
                && part.bytes().all(|c| c.is_ascii_digit())
                && let Ok(n) = part.parse()
            {
                return Ok(n);
            }
            Err(format!("invalid numeric version {text:?}"))
        })
        .collect()
}

impl FromStr for Version {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        components(text).map(Self)
    }
}

impl Version {
    // Keep the precision of the reported version for display. Compare and
    // deduplicate using only its significant components.
    fn significant(&self) -> &[u32] {
        let mut parts = self.0.as_slice();
        while let [rest @ .., 0] = parts {
            parts = rest;
        }
        parts
    }
}

impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        self.significant() == other.significant()
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.significant().cmp(other.significant())
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl std::hash::Hash for Version {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(self.significant(), state);
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, n) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(".")?;
            }
            write!(f, "{n}")?;
        }
        Ok(())
    }
}

impl Version {
    /// Compare at the precision of the release line. For example, 3.1 is
    /// within a ceiling of 3 but exceeds a ceiling of 3.0.
    pub(crate) fn compare_line(&self, line: &[u32]) -> std::cmp::Ordering {
        self.0
            .iter()
            .copied()
            .chain(std::iter::repeat(0))
            .take(line.len())
            .cmp(line.iter().copied())
    }
}
