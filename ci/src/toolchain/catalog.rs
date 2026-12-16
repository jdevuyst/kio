//! Compatibility declarations. Provisioning resolves environment names to exact pins.
use super::{Baseline, Catalog, Execution, Host, JavaScript, Support};
use Execution::{CheckedQuickJs, Compiler, CompilerAndRuntime, Interpreter, QuickJs};

static ES2020: JavaScript = JavaScript {
    edition: "es2020",
    node: Support::from_floor(&[14], "node14"),
};

pub static CATALOG: Catalog = Catalog(&[
    Host {
        name: "js",
        runner_cache: None,
        latest: "development",
        baselines: &[Baseline {
            name: ES2020.edition,
            execution: QuickJs(&ES2020),
        }],
    },
    Host {
        name: "ts",
        runner_cache: None,
        latest: "development",
        baselines: &[Baseline {
            name: "v5_0",
            execution: CheckedQuickJs {
                javascript: &ES2020,
                checker: Support::from_floor(&[5, 0], "typescript5_0"),
            },
        }],
    },
    Host {
        name: "python",
        runner_cache: None,
        latest: "development",
        baselines: &[Baseline {
            name: "v3_10",
            execution: Interpreter(Support::from_floor(&[3, 10], "python3_10")),
        }],
    },
    Host {
        name: "rust",
        runner_cache: Some("rlib"),
        latest: "development",
        baselines: &[Baseline {
            name: "v1_100",
            execution: Compiler(Support::from_floor(&[1, 100], "rust1_100")),
        }],
    },
    Host {
        name: "go",
        runner_cache: Some("go"),
        latest: "development",
        baselines: &[Baseline {
            name: "v1_27",
            execution: Compiler(Support::from_floor(&[1, 27], "go1_27")),
        }],
    },
    Host {
        name: "java",
        runner_cache: Some("java"),
        latest: "development",
        baselines: &[Baseline {
            name: "v21",
            execution: CompilerAndRuntime(Support::from_floor(&[21], "development")),
        }],
    },
    Host {
        name: "swift",
        runner_cache: Some("swift"),
        latest: "development",
        baselines: &[Baseline {
            name: "v6_4",
            execution: Compiler(Support::from_floor(&[6, 4], "development")),
        }],
    },
    Host {
        name: "haskell",
        runner_cache: Some("haskell"),
        latest: "development",
        baselines: &[Baseline {
            name: "ghc9_10",
            execution: Compiler(Support::from_floor(&[9, 10], "development")),
        }],
    },
]);
