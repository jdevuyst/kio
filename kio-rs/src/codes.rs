//! Public keywords used in compiler reports, editor diagnostics and the offline manual.

use crate::exit_code::ExitCode;

macro_rules! problem_codes {
    (
        families { $( $family:ident => $family_slug:literal, $category:ident; )* }
        details { $( $detail:ident => $detail_slug:literal, $parent:ident; )* }
        warnings { $( $warning:ident => $warning_slug:literal; )* }
    ) => {
        #[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum ProblemCode {
            $( $family, )*
            $( $detail, )*
            $( $warning, )*
        }

        impl ProblemCode {
            pub const ALL: &'static [Self] = &[
                $( Self::$family, )* $( Self::$detail, )* $( Self::$warning, )*
            ];

            pub const fn keyword(self) -> &'static str {
                match self {
                    $( Self::$family => $family_slug, )*
                    $( Self::$detail => $detail_slug, )*
                    $( Self::$warning => $warning_slug, )*
                }
            }

            pub fn from_keyword(keyword: &str) -> Option<Self> {
                match keyword {
                    $( $family_slug => Some(Self::$family), )*
                    $( $detail_slug => Some(Self::$detail), )*
                    $( $warning_slug => Some(Self::$warning), )*
                    _ => None,
                }
            }

            pub const fn is_warning(self) -> bool {
                matches!(self, $( Self::$warning )|*)
            }

            pub const fn exit_category(self) -> Option<ExitCode> {
                match self {
                    $( Self::$family => Some(ExitCode::$category), )*
                    $( Self::$detail => Some(ExitCode::$parent), )*
                    $( Self::$warning => None, )*
                }
            }

        }
    };
}

problem_codes! {
    families {
        InternalError => "internal-error", Internal;
        ParseError => "parse-error", Parse;
        ImportError => "import-error", Import;
        NameResolutionError => "name-resolution-error", NameRes;
        TypeError => "type-error", Type;
        MacroError => "macro-error", Macro;
        TotalityError => "totality-error", Totality;
        BridgeError => "bridge-error", Bridge;
        DependencyError => "dependency-error", Dep;
    }
    details {
        LiteralTypeNeeded => "literal-type-needed", Type;
        MacroRejected => "macro-rejected", Macro;
    }
    warnings {
        UnusedBinding => "unused-binding";
        UnusedImport => "unused-import";
        UnusedPrivateDeclaration => "unused-private-declaration";
        UnusedScopedDeclaration => "unused-scoped-declaration";
        CacheWriteFailed => "cache-write-failed";
        UnrecordedSignatureBreak => "unrecorded-signature-break";
        UnimportableTargetName => "unimportable-target-name";
        NonportableTargetName => "nonportable-target-name";
        NonportableOutputPath => "nonportable-output-path";
        SkippedUnsupportedTarget => "skipped-unsupported-target";
        SignatureDraftNetZero => "signature-draft-net-zero";
        BreakingDependencyUpdate => "breaking-dependency-update";
        PartialDependencySelection => "partial-dependency-selection";
    }
}

impl ProblemCode {
    pub fn manual_path(self) -> String {
        format!("docs/codes/entries/{}.md", self.keyword())
    }
}
