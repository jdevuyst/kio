//! Independent host programs for each concrete generation. Their tools
//! can differ from those of ordinary cases on the embedded engine.
use super::{Breadth, Consumer, Endpoints, Policy, Pool, Request, Selection, Versions};
use crate::toolchain::{Baseline, CATALOG, Execution, Host, Support, verified::Pin};
use std::{collections::BTreeMap, fs, path::Path};

const TABLE: &str = "test-data/meta/baseline-witnesses.tsv";

#[derive(Debug, Clone)]
pub struct Witness {
    pub host: &'static Host,
    pub generation: &'static Baseline,
    pub case: String,
    pub driver: &'static str,
}

impl Witness {
    /// The JS host runs Node. TS checks the declared generation with tsc
    /// and runs its driver with the Node from that same verified environment.
    pub fn support(&self) -> &'static Support {
        self.generation.execution.host_tool()
    }

    pub(crate) fn selection(&self, endpoints: Endpoints) -> Selection<'static> {
        let policy = match endpoints {
            Endpoints::Lower => Policy::Lower,
            Endpoints::Upper => Policy::Upper,
            Endpoints::Both => Policy::Both,
        };
        Selection {
            pool: Pool::Named,
            breadth: Breadth::All,
            requests: vec![Request {
                host: self.host,
                versions: Versions::Policy(policy),
                consumer: Consumer::Witness(self.generation.name),
            }],
        }
    }

    pub fn pins(&self, endpoints: Endpoints) -> Vec<Pin> {
        endpoints.pins(self.host, self.support())
    }
}

pub fn catalog(root: &Path) -> Result<Vec<Witness>, String> {
    let path = root.join(TABLE);
    fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|table| read(&table))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn read(table: &str) -> Result<Vec<Witness>, String> {
    let mut entries = BTreeMap::new();
    for row in table
        .lines()
        .filter(|s| !s.starts_with('#') && !s.is_empty())
    {
        let mut fields = row.split_whitespace();
        let (Some(host), Some(generation), Some(case), Some(driver), None) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            return Err(format!("invalid host witness: {row}"));
        };
        if !case
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        {
            return Err(format!("invalid host witness case: {case}"));
        }
        if entries.insert((host, generation), (case, driver)).is_some() {
            return Err(format!("duplicate host witness for {host}/{generation}"));
        }
    }
    let mut witnesses = Vec::new();
    for host in CATALOG.hosts() {
        for generation in host.baselines {
            let key = (host.name, generation.name);
            let (case, driver) = entries
                .remove(&key)
                .ok_or_else(|| format!("missing host witness for {}/{}", key.0, key.1))?;
            let expected = match &generation.execution {
                Execution::QuickJs(js) => js.edition,
                Execution::CheckedQuickJs { .. } => "es2022-driver",
                Execution::Compiler(_)
                | Execution::CompilerAndRuntime(_)
                | Execution::Interpreter(_) => "baseline",
            };
            if driver != expected {
                return Err(format!(
                    "wrong driver for {}/{}: expected {expected}, got {driver}",
                    key.0, key.1
                ));
            }
            witnesses.push(Witness {
                host,
                generation,
                case: case.to_owned(),
                driver: expected,
            });
        }
    }
    if let Some(((host, generation), _)) = entries.first_key_value() {
        return Err(format!("unknown host witness for {host}/{generation}"));
    }
    Ok(witnesses)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checkout() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
    }

    #[test]
    fn every_endpoint_plan_selects_only_the_declared_pins_and_generation() {
        for example in catalog(checkout()).unwrap() {
            for ends in [Endpoints::Lower, Endpoints::Upper, Endpoints::Both] {
                let selection = example.selection(ends);
                assert_eq!(
                    selection.ordinary_pins(),
                    example.pins(ends).into_iter().collect()
                );
                let [request] = &selection.requests[..] else {
                    panic!("expected a single backend")
                };
                assert_eq!(
                    request.baselines().map(|b| b.name).collect::<Vec<_>>(),
                    [example.generation.name]
                );
                assert!(selection.resolve(&[]).is_err());
            }
        }
    }

    #[test]
    fn missing_duplicate_unknown_and_misclassified_witnesses_fail() {
        assert!(read("").unwrap_err().contains("missing"));
        assert!(
            read("js es2020 a es2020\njs es2020 b es2020")
                .unwrap_err()
                .contains("duplicate")
        );
        assert!(
            read(&format!(
                "{}\nextra v1 fixture baseline",
                fs::read_to_string(checkout().join(TABLE)).unwrap()
            ))
            .unwrap_err()
            .contains("unknown")
        );
        assert!(
            read("js es2020 fixture baseline")
                .unwrap_err()
                .contains("wrong driver")
        );
        assert!(
            read("js es2020 ../bad es2020")
                .unwrap_err()
                .contains("invalid host witness case")
        );
    }

    #[test]
    fn every_fixed_host_has_a_real_case() {
        let root = checkout();
        for witness in catalog(root).unwrap() {
            let case = root
                .join("test-data/emissions")
                .join(witness.host.name)
                .join(&witness.case);
            for file in [
                "HOST_INTERFACE",
                "run.sh",
                "expected.exit",
                "expected.stdout",
            ] {
                assert!(
                    case.join(file).is_file(),
                    "missing {file} in {}",
                    case.display()
                );
            }
            assert!(!witness.pins(Endpoints::Both).is_empty());
        }
    }

    #[test]
    fn fixed_hosts_select_real_tools_instead_of_an_embedded_engine() {
        let witnesses = catalog(checkout()).unwrap();
        let ids = |name, endpoints| {
            witnesses
                .iter()
                .find(|r| r.host.name == name)
                .unwrap()
                .pins(endpoints)
                .into_iter()
                .map(|pin| pin.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids("js", Endpoints::Both), ["node14", "development"]);
        assert_eq!(ids("ts", Endpoints::Both), ["typescript5_0", "development"]);
        assert_eq!(ids("ts", Endpoints::Lower), ["typescript5_0"]);
        assert_eq!(ids("js", Endpoints::Upper), ["development"]);
        assert_eq!(ids("java", Endpoints::Both), ["development"]);
    }
}
