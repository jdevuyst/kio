//! Exit codes per `specs/exit-codes.md`.
//!
//! Each variant maps to a distinct process exit status from the
//! spec table.
//!
//! Tests under `test-data/goldens/` assert on the numeric value via
//! `expected.exit`.

// Keep variant order independent of the process status. The internal
// tooling inventory and the exit mapping come from the same rows.
macro_rules! exit_codes {
    ($( $(#[$attr:meta])* $name:ident => $status:literal, )+) => {
        #[derive(Copy, Clone, Debug, PartialEq, Eq)]
        pub enum ExitCode {
            $( $(#[$attr])* $name, )+
        }

        impl ExitCode {
            #[cfg(test)]
            pub(crate) const ALL: &'static [Self] = &[$(Self::$name,)+];

            pub fn as_i32(self) -> i32 {
                match self {
                    $(Self::$name => $status,)+
                }
            }
        }
    };
}

exit_codes! {
    Success => 0,
    Internal => 1,
    Usage => 2,
    Compile => 10,
    Parse => 11,
    Import => 12,
    NameRes => 13,
    Type => 14,
    Macro => 15,
    Totality => 16,
    Bridge => 20,
    /// Dependency / resolution error (non-specific) per
    /// `specs/exit-codes.md`'s reserved `3x` tier. Numerically `30`:
    /// an unresolvable remote, a locked commit unobtainable, a lock out
    /// of sync with the `*.dep.kio` set, a malformed lock, a
    /// dependency-name / local-root collision, a dependency missing or
    /// carrying a malformed `<pkg>.sig.kio`, or a tampered upgrade.
    /// Finer `31`–`39` can factor out later.
    Dep => 30,
    Build => 40,
    /// Code or documentation rendered successfully but differs from disk.
    BuildDiff => 41,
    /// `kio test`: at least one `equiv` block did not verify (its
    /// `term`s reduced to ≥2 distinct normal forms, or otherwise
    /// failed cleanly). Per `specs/exit-codes.md`'s `5x` tier.
    TestFailure => 50,
    /// `kio fmt --check`: at least one input file's canonical form
    /// differs from its source, including input read from stdin.
    FmtDiff => 60,
    /// `kio doc`: a Kiodoc contract violation in one of the visited
    /// markdown files, or a snippet whose `kio check` exit didn't
    /// match its declared `check_exit_code` (default `0`).
    /// Numerically `70` per the `7x` doc-check tier in
    /// `specs/exit-codes.md`; `71`–`79` are reserved for later.
    /// See `specs/kiodoc.md` for the directive contract.
    DocError => 70,
    /// `kio sig status`: the live contract surface breaks the last
    /// sealed contract and the break is **unrecorded**. Numerically
    /// `80`, the highest-precedence state in the `8x` `kio sig status`
    /// command tier. The `1x` typecheck cascade short-circuits before
    /// any sig comparison, so a malformed package never reports `8x`.
    SigIncompatible => 80,
    /// `kio sig status`: an unrecorded *compatible* delta — the live
    /// surface drifted from the sealed contract in a backward-compatible
    /// way that the draft does not yet record. Numerically `81`.
    SigStale => 81,
    /// `kio sig status`: a break **is** recorded in the draft but not
    /// yet sealed (run `kio sig commit`). Numerically `82`. Outranks `81`
    /// in the status precedence (a recorded-but-unsealed break is not
    /// "clean"), but is outranked by `80` (an unrecorded break).
    SigUnsealedBreak => 82,
    /// A successful check emitted a warning under the strict warning policy.
    WarningsDenied => 90,
}

#[test]
fn exit_statuses_are_distinct_process_codes() {
    let mut seen = std::collections::BTreeSet::new();
    for code in ExitCode::ALL {
        let status = code.as_i32();
        assert!(
            u8::try_from(status).is_ok() && seen.insert(status),
            "{code:?} = {status}"
        );
    }
}
