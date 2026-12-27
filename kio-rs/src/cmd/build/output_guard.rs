use super::*;
use crate::package_collection::{PreparedBuildInputs, prepare_build_inputs};
#[cfg(test)]
use crate::path_comparison::normalize;
use crate::path_comparison::{PathUse, normalize_with_links};
use std::collections::{BTreeMap, BTreeSet};

mod destinations;
pub(super) use destinations::OutputGuard;

pub(super) enum PackagePlan {
    Ready {
        inputs: Box<PreparedBuildInputs>,
        selected: Vec<usize>,
    },
    Failed {
        paths: Vec<PathBuf>,
        block: Option<Box<crate::ast::BuildBlock>>,
        code: ExitCode,
        stderr: String,
    },
}

impl PackagePlan {
    fn block(&self) -> Option<&crate::ast::BuildBlock> {
        match self {
            Self::Ready { inputs, .. } => inputs.manifest.package_file.build.as_ref(),
            Self::Failed { block, .. } => block.as_deref(),
        }
    }

    fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        let (files, links): (&[PathBuf], &[PathBuf]) = match self {
            Self::Ready { inputs, .. } => (&inputs.files, &inputs.boundary_links),
            Self::Failed { paths, .. } => (paths, &[]),
        };
        files.iter().chain(links)
    }
}

pub(super) fn prepare(pkg_dir: &Path, target_ids: &[String]) -> PackagePlan {
    let mut cap = CapturedOutput::new();
    let mut paths = Vec::new();
    let mut block = None;
    let result = (|| {
        let marker = package_marker(pkg_dir, &mut cap)?;
        paths.push(marker.clone());
        let inputs = prepare_build_inputs(pkg_dir, &marker, &mut paths).map_err(|error| {
            let failure = check::AnalysisFailure::from_walk_error(error, BTreeMap::new());
            check::render_analysis_failure(&failure, &mut cap.stderr)
        })?;
        let selected = match select(&inputs, target_ids) {
            Ok(selected) => selected,
            Err(message) => {
                cap_errln!(cap, "error: {message}");
                // Other packages can still publish. Keep the declarations
                // that protect this package even if no target can run.
                paths = inputs.files;
                paths.extend(inputs.boundary_links);
                block = inputs.manifest.package_file.build.map(Box::new);
                return Err(ExitCode::Build);
            }
        };
        Ok((inputs, selected))
    })();
    match result {
        Ok((inputs, selected)) => PackagePlan::Ready {
            inputs: Box::new(inputs),
            selected,
        },
        Err(code) => PackagePlan::Failed {
            paths,
            block,
            code,
            stderr: cap.stderr,
        },
    }
}

pub(super) fn select(
    inputs: &PreparedBuildInputs,
    target_ids: &[String],
) -> Result<Vec<usize>, String> {
    let Some(block) = inputs.manifest.package_file.build.as_ref() else {
        return if target_ids.is_empty() {
            Err(format!(
                "the package's package file has no `build {{ … }}` block — kio build requires one to name the compilation targets (see {})",
                crate::documentation_help("{base}/specs/package.md#build-target-files")
            ))
        } else {
            Ok(Vec::new())
        };
    };
    check_unique_ids(block)?;
    if target_ids.is_empty() {
        return Ok((0..block.targets.len()).collect());
    }
    let mut selected = Vec::new();
    for id in target_ids {
        let Some(index) = block.targets.iter().position(|target| target.name() == id) else {
            continue;
        };
        if !selected.contains(&index) {
            selected.push(index);
        }
    }
    Ok(selected)
}

pub(super) fn validate_target_names(
    plans: &BTreeMap<PathBuf, PackagePlan>,
    names: &[String],
) -> Result<(), String> {
    for name in names {
        let found = plans.values().any(|plan| {
            let PackagePlan::Ready { inputs, selected } = plan else {
                return false;
            };
            inputs
                .manifest
                .package_file
                .build
                .as_ref()
                .is_some_and(|block| {
                    selected
                        .iter()
                        .any(|&index| block.targets[index].name() == name)
                })
        });
        if !found {
            return Err(format!(
                "unknown target name `{}` in the selected packages",
                name.escape_debug()
            ));
        }
    }
    Ok(())
}

pub(super) fn validate(plans: &BTreeMap<PathBuf, PackagePlan>) -> Result<OutputGuard, String> {
    let mut outputs = Vec::new();
    for plan in plans.values() {
        let PackagePlan::Ready { inputs, selected } = plan else {
            continue;
        };
        if selected.is_empty() {
            continue;
        }
        let block = inputs
            .manifest
            .package_file
            .build
            .as_ref()
            .expect("selected build block");
        for &index in selected {
            let target = &block.targets[index];
            if BuildTarget::from_id(&target.backend).is_none() {
                continue;
            }
            NativeNames::resolve(target, &inputs.manifest.package_file.name)
                .map_err(|error| format!("target `{}`: {error}", target.name().escape_debug()))?;
            let mut entries = target.entries.iter().filter(|entry| entry.key == "out");
            let Some(entry) = entries.next() else {
                continue;
            };
            // These invalid targets fail in backend validation before any writes.
            if entries.next().is_some() || Path::new(entry.string_value()).is_absolute() {
                continue;
            }
            let (path, links) =
                normalize_with_links(&inputs.root.join(entry.string_value()), PathUse::Output)
                    .map_err(|error| {
                        format!(
                            "cannot resolve output `{}` for target `{}`: {error}",
                            entry.string_value(),
                            target.name().escape_debug()
                        )
                    })?;
            outputs.push(destinations::Output {
                root: inputs.root.clone(),
                target: target.name().to_owned(),
                owner: crate::output_layout::Owner::target(
                    &inputs.manifest.package_file.name,
                    target,
                ),
                package: inputs.manifest.package_file.name.clone(),
                configured: entry.string_value().to_owned(),
                path,
                spellings: links.output_spellings,
            });
        }
    }
    let mut guard = OutputGuard::new(outputs)?;
    for plan in plans.values() {
        if let PackagePlan::Ready { inputs, .. } = plan
            && let Some(block) = &inputs.manifest.package_file.build
        {
            guard
                .layout
                .collect(&inputs.root, block)
                .map_err(|(_, message)| message)?;
        }
    }
    guard.layout.validate().map_err(|(_, message)| message)?;
    protect_inputs(&mut guard, plans.values())?;
    Ok(guard)
}

pub(super) fn protect_for_write(
    guard: &mut OutputGuard,
    plans: &BTreeMap<PathBuf, PackagePlan>,
    others: &[PathBuf],
) -> Result<(), String> {
    for (root, plan) in plans {
        if matches!(plan, PackagePlan::Failed { .. }) {
            guard.layout.protect_package(root, plan.block())?;
        } else if let Some(docs) = plan.block().and_then(|block| block.docs.as_ref()) {
            guard.layout.protect_declared_docs(root, docs)?;
        }
    }
    for root in others {
        let plan = prepare(root, &[]);
        guard.layout.protect_package(root, plan.block())?;
        protect_inputs(guard, std::iter::once(&plan))?;
    }
    for output in &guard.outputs {
        guard
            .layout
            .protect_enclosing_package(&output.root.join(&output.configured))?;
    }
    Ok(())
}

fn protect_inputs<'a>(
    guard: &mut OutputGuard,
    plans: impl Iterator<Item = &'a PackagePlan>,
) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for plan in plans {
        for path in plan.paths() {
            let access = if path.is_absolute() {
                path.clone()
            } else {
                std::env::current_dir()
                    .map_err(|e| e.to_string())?
                    .join(path)
            };
            // The collector skips directory symlinks, but a file symlink can
            // itself require other links to reach the known input.
            let resolved = fs::canonicalize(&access).ok();
            if resolved.as_ref() != Some(&access) && access.is_symlink() {
                guard.layout.protect_input_link(&access);
            }
            for input in std::iter::once(access).chain(resolved) {
                if !seen.insert(input.clone()) {
                    continue;
                }
                guard.protect_input(&input, path)?;
            }
        }
    }
    Ok(())
}

/// Describe the same selected manifests without parsing or checking module bodies.
pub(super) fn describe_outputs(
    plans: &BTreeMap<PathBuf, PackagePlan>,
) -> Result<Vec<PlannedOutput>, String> {
    let mut outputs = Vec::new();
    for plan in plans.values() {
        let PackagePlan::Ready { inputs, selected } = plan else {
            return Err("cannot describe a failed package plan".to_owned());
        };
        if selected.is_empty() {
            continue;
        }
        let package = &inputs.manifest.package_file;
        let block = package.build.as_ref().expect("selected build block");
        for &index in selected {
            let target = &block.targets[index];
            let mut entries = target.entries.iter().filter(|entry| entry.key == "out");
            let entry = entries
                .next()
                .ok_or_else(|| "selected target has no `out`".to_owned())?;
            if entries.next().is_some() || Path::new(entry.string_value()).is_absolute() {
                return Err("selected target needs exactly one relative `out`".to_owned());
            }
            // Emission removes and recreates a configured leaf symlink. Keep
            // its access path; the conflict preflight separately checks aliases.
            let output_dir = inputs.root.join(entry.string_value());
            let namespace = if matches!(target.backend.as_str(), "ts" | "python") {
                NativeNames::resolve(target, &package.name)?.map(|names| names.code)
            } else {
                None
            };
            outputs.push(PlannedOutput {
                package_root: inputs.root.clone(),
                target: target.name().to_owned(),
                backend: target.backend.clone(),
                baseline: BuildTarget::from_id(&target.backend)
                    .ok_or_else(|| format!("unknown backend `{}`", target.backend))?
                    .resolve_baseline(target)?,
                output_dir,
                namespace,
            });
        }
    }
    Ok(outputs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalization_requires_an_absolute_access_path() {
        assert!(normalize(Path::new("missing/relative")).is_err());
        #[cfg(windows)]
        assert!(normalize(Path::new("C:missing-relative-output")).is_err());
    }

    fn package(root: &Path, targets: &str) {
        fs::create_dir_all(root).unwrap();
        fs::write(
            root.join("app.pkg.kio"),
            format!("pkg app; build {{ {targets} }}"),
        )
        .unwrap();
    }

    fn plans(roots: &[&Path], ids: &[&str]) -> BTreeMap<PathBuf, PackagePlan> {
        roots
            .iter()
            .map(|root| {
                (
                    root.to_path_buf(),
                    prepare(
                        root,
                        &ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>(),
                    ),
                )
            })
            .collect()
    }

    #[test]
    fn selected_outputs_compare_components_and_deduplicate_identity() {
        let dir = tempfile::tempdir().unwrap();
        for (targets, conflict) in [
            (
                "target js { out \"out\"; }; target rust { out \"out\"; }",
                true,
            ),
            (
                "target js { out \"out\"; }; target rust { out \"out/rs\"; }",
                true,
            ),
            (
                "target js { out \"out/a/../rs\"; }; target rust { out \"out/rs\"; }",
                true,
            ),
            (
                "target js { out \"out/js\"; }; target rust { out \"out/js2\"; }",
                false,
            ),
            (
                "target js { out \"../external\"; }; target rust { out \"out/rs\"; }",
                false,
            ),
        ] {
            package(dir.path(), targets);
            assert_eq!(
                validate(&plans(&[dir.path()], &[])).is_err(),
                conflict,
                "{targets}"
            );
            assert_eq!(
                validate(&plans(&[dir.path()], &["js", "js"])).is_err(),
                conflict,
                "{targets}"
            );
            let plan = prepare(dir.path(), &["js".to_owned(), "js".to_owned()]);
            assert!(matches!(plan, PackagePlan::Ready { selected, .. } if selected == [0]));
        }
    }

    #[test]
    fn every_registered_backend_protects_known_inputs() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("src")).unwrap();
        fs::write(dir.path().join("src/main.kio"), "mod main;").unwrap();
        for backend in BuildTarget::ALL {
            for header in [
                backend.id().to_owned(),
                format!("({}, \"named\")", backend.id()),
            ] {
                package(dir.path(), &format!("target {header} {{ out \"src\"; }}"));
                let error = validate(&plans(&[dir.path()], &[])).unwrap_err();
                assert!(error.contains("package sources"), "{error}");
            }
        }
    }

    #[test]
    fn named_targets_select_exactly_and_share_output_preflight() {
        let dir = tempfile::tempdir().unwrap();
        package(
            dir.path(),
            r#"target (js, "web") { out "out" }; target (js, "worker") { out "out/worker" }"#,
        );
        assert!(
            validate(&plans(&[dir.path()], &[]))
                .unwrap_err()
                .contains("conflicting output")
        );
        assert!(
            validate(&plans(&[dir.path()], &["web", "web"]))
                .unwrap_err()
                .contains("conflicting output")
        );
        package(
            dir.path(),
            r#"target (js, "web") { out "out/web" }; target (js, "worker") { out "out/worker" }"#,
        );
        assert!(validate(&plans(&[dir.path()], &["web", "web"])).is_ok());
        assert!(
            matches!(prepare(dir.path(), &["web".to_owned(), "web".to_owned()]),
            PackagePlan::Ready { selected, .. } if selected == [0])
        );
        let no_matches = plans(&[dir.path()], &["js"]);
        assert!(
            validate_target_names(&no_matches, &["js".to_owned()])
                .unwrap_err()
                .contains("unknown target name")
        );
        assert!(validate(&no_matches).is_ok());
    }

    #[test]
    fn dependency_lock_and_signature_inputs_are_protected() {
        for name in ["dependency.dep.kio", "dependency.lock.kio", "app.sig.kio"] {
            let dir = tempfile::tempdir().unwrap();
            package(dir.path(), &format!("target js {{ out \"{name}\"; }}"));
            fs::write(dir.path().join(name), "read only after preflight").unwrap();
            let error = validate(&plans(&[dir.path()], &[])).unwrap_err();
            assert!(error.contains(name), "{error}");
        }
    }

    #[test]
    fn manifest_read_failure_retains_collected_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let good = root.join("good");
        let bad = root.join("bad");
        package(&good, "target js { out \"../bad/src/retained\"; }");
        package(&bad, "target js { out \"out\"; }");
        fs::create_dir_all(bad.join("src/retained")).unwrap();
        let input = bad.join("src/retained/main.kio");
        fs::write(&input, "mod retained/main;").unwrap();
        let marker = bad.join("app.pkg.kio");
        let (failed, attempts) =
            crate::package_collection::import_grammar_with_denied_reads([marker.clone()], || {
                prepare(&bad, &[])
            });
        assert_eq!(attempts, [marker]);
        assert!(matches!(&failed, PackagePlan::Failed { paths, .. } if paths.contains(&input)));
        let plans = BTreeMap::from([(good.clone(), prepare(&good, &[])), (bad, failed)]);
        assert!(validate(&plans).unwrap_err().contains("retained/main.kio"));
    }

    #[test]
    fn cross_package_outputs_and_failed_package_inputs_share_preflight() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        package(&a, "target js { out \"../shared\"; }");
        package(&b, "target rust { out \"../shared/rs\"; }");
        assert!(
            validate(&plans(&[&a, &b], &[]))
                .unwrap_err()
                .contains("conflicting output")
        );
        package(&a, "target js { out \"../b\"; }");
        fs::write(b.join("app.pkg.kio"), "pkg app; build { invalid }").unwrap();
        let plans = plans(&[&a, &b], &[]);
        assert!(matches!(
            plans.get(&b),
            Some(PackagePlan::Failed {
                code: ExitCode::Parse,
                ..
            })
        ));
        assert!(validate(&plans).unwrap_err().contains("contains input"));
    }

    #[cfg(unix)]
    #[test]
    fn aliases_resolve_before_parent_components_and_protect_both_input_paths() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let canonical = fs::canonicalize(dir.path()).unwrap();
        let root = canonical.join("pkg");
        let outside = canonical.join("outside");
        fs::create_dir_all(outside.join("nested")).unwrap();
        package(&root, "target js { out \"src\"; }");
        fs::create_dir(root.join("src")).unwrap();
        fs::write(outside.join("main.kio"), "mod main;").unwrap();
        symlink(outside.join("main.kio"), root.join("src/main.kio")).unwrap();
        symlink(outside.join("nested"), root.join("link")).unwrap();
        assert_eq!(
            normalize(&root.join("link/../shared")).unwrap(),
            outside.join("shared")
        );
        assert!(
            validate(&plans(&[&root], &[]))
                .unwrap_err()
                .contains("package sources")
        );
        package(&root, "target js { out \"../outside\"; }");
        assert!(
            validate(&plans(&[&root], &[]))
                .unwrap_err()
                .contains("contains input")
        );
        package(
            &root,
            "target js { out \"link\"; }; target rust { out \"../outside/nested\"; }",
        );
        assert!(
            validate(&plans(&[&root], &[]))
                .unwrap_err()
                .contains("conflicting output")
        );
    }
}
