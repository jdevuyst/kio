//! Kio-only modules — the kio binary's front-end pipeline.
//!
//! Hosts the [`FullPipeline`] implementation that folds operators, lowers
//! `Surface → Desugared → Lowered`, checks the Lowered package, substitutes its
//! recorded completions into Prime, and runs standalone Prime validation. The
//! kio binary's `check.rs` driver dispatches through this implementation.
//!
//! This module and its dependents (`desugar`, `macro_registry`,
//! `label_elab`, `op_fold`, `substitute`, `typecheck_full`) are gated
//! behind `#[cfg(feature = "surface")]`, so they don't compile into the
//! kio-prime binary's slice. The Kio'-only mirror lives under
//! [`crate::prime`] (gated behind `#[cfg(feature = "prime")]`).

use std::path::PathBuf;

use crate::ast::{Desugared, Lowered, Module, PackageFile, Prime, Surface};
use crate::pass::desugar::{
    PackageLiteralAliases, collect_package_literal_aliases, desugar_module_with_imports,
    desugar_package_file, desugar_package_with_imports,
};
use crate::pass::label_elab;
use crate::pass::op_fold;
use crate::pass::resolve::{LocatedError, ModuleEntry, Package, PackageFileEntry};
use crate::pass::typecheck_full;
use crate::pipeline::Pipeline;

/// The kio binary's front-end pipeline: full Kio with the
/// elaboration-aware typer.
pub struct FullPipeline;

pub struct FullLoweringContext {
    package_ops: op_fold::PackageOpScope,
    block_scope: crate::pass::surface_registry::PackageBlockScope,
    literal_aliases: PackageLiteralAliases,
    label_tables: label_elab::PackageLabelTables,
    lowered_package_file: Option<PackageFile<Lowered>>,
}

#[cfg(feature = "lsp")]
pub(crate) struct LspSourceDeclarations {
    pub callables: Vec<op_fold::ResolvedCallableDeclaration>,
    pub blocks: Vec<crate::pass::surface_registry::ResolvedBlockDeclaration>,
    /// Complete only for full-package LSP lowering; focused summaries do not
    /// fold every body and therefore cannot establish declaration liveness.
    pub operator_uses: Vec<op_fold::ResolvedOperatorUse>,
}

#[cfg(feature = "lsp")]
impl FullLoweringContext {
    pub(crate) fn try_lsp_source_declarations(
        &self,
        only_source_module: Option<&str>,
        mut is_cancelled: impl FnMut() -> bool,
    ) -> Option<LspSourceDeclarations> {
        Some(LspSourceDeclarations {
            callables: self
                .package_ops
                .try_resolved_callable_declarations(only_source_module, &mut is_cancelled)?,
            blocks: self
                .block_scope
                .try_resolved_declarations(only_source_module, is_cancelled)?,
            operator_uses: Vec::new(),
        })
    }
}

#[allow(clippy::type_complexity)]
fn lower_projected_package_named_observed<T>(
    modules: Vec<(PathBuf, Module<Surface>)>,
    package_file: Option<PackageFile<Surface>>,
    package_name: Option<&str>,
    #[cfg(feature = "lsp")] operator_uses: Option<&mut Vec<op_fold::ResolvedOperatorUse>>,
    observe: impl FnOnce(
        &op_fold::PackageOpScope,
        &crate::pass::surface_registry::PackageBlockScope,
        &[(PathBuf, Module<Surface>)],
    ) -> Option<T>,
) -> Result<
    Option<(
        Vec<(PathBuf, Module<Lowered>)>,
        Option<PackageFile<Lowered>>,
        T,
    )>,
    LocatedError,
> {
    let written: std::collections::HashMap<_, _> = modules
        .iter()
        .map(|(file, module)| {
            (
                file.clone(),
                (
                    crate::scope_walk::macro_calls(module),
                    imports_comptime(module),
                ),
            )
        })
        .collect();
    let block_scope = crate::pass::surface_registry::PackageBlockScope::from_modules(&modules)?;
    // Operator folding and any observer projection share this one validated
    // package scope. Rebuilding it after folding would repeat declaration
    // validation and could let editor-only facts drift from lowering.
    #[cfg(feature = "lsp")]
    let folded_result = match operator_uses {
        Some(operator_uses) => op_fold::fold_package_named_for_lsp(modules, package_name).map(
            |(modules, scope, uses)| {
                *operator_uses = uses;
                (modules, scope)
            },
        ),
        None => op_fold::fold_package_named_with_scope(modules, package_name),
    };
    #[cfg(not(feature = "lsp"))]
    let folded_result = op_fold::fold_package_named_with_scope(modules, package_name);
    let (mut folded, package_ops) =
        folded_result.map_err(|(file_path, error)| LocatedError { file_path, error })?;
    let Some(observation) = observe(&package_ops, &block_scope, &folded) else {
        return Ok(None);
    };
    let folded_package_file = match package_file {
        None => None,
        Some(e) => Some(
            op_fold::fold_package_file_in_package(e, &package_ops).map_err(|error| {
                LocatedError {
                    file_path: PathBuf::from("<package-file>"),
                    error,
                }
            })?,
        ),
    };
    let package_literal_aliases = collect_package_literal_aliases(&folded, package_name);
    for (file_path, module) in &mut folded {
        crate::pass::block_projection::project_module(module, &block_scope, &written[file_path].0)
            .map_err(|error| LocatedError {
                file_path: file_path.clone(),
                error,
            })?;
    }
    let desugared = desugar_package_with_imports(folded, &package_literal_aliases)?;

    let desugared_package_file = match folded_package_file {
        None => None,
        Some(e) => {
            let lowered = desugar_package_file(e).map_err(|error| LocatedError {
                file_path: PathBuf::from("<package-file>"),
                error,
            })?;
            Some(lowered)
        }
    };

    let (mut lowered, lowered_package_file) =
        label_elab::elaborate_package(desugared, desugared_package_file)?;
    for (file_path, module) in &mut lowered {
        check_routed_comptime(module, written[file_path].1).map_err(|error| LocatedError {
            file_path: file_path.clone(),
            error,
        })?;
    }
    Ok(Some((lowered, lowered_package_file, observation)))
}

fn imports_comptime<P: crate::ast::Phase>(module: &Module<P>) -> bool {
    module
        .imports
        .iter()
        .any(|import| matches!(import.kind, crate::ast::ImportKind::Comptime))
}

// An operator may require a primitive call without introducing source
// types or literal syntax. Folding checks written callables before
// replacement. Once labels and patterns are lowered, the shared lexical
// walk can distinguish free type references from named type parameters.
fn check_routed_comptime(
    module: &mut Module<Lowered>,
    written: bool,
) -> Result<(), crate::error::Error> {
    use crate::ast::{Expr, Type, TypeParam};
    use crate::comptime::ComptimeBuiltin;
    use crate::error::Error;
    use crate::pass::visit_mut::{self, TypecheckVisitMut};
    use crate::span::Span;
    if written || !imports_comptime(module) {
        return Ok(());
    }
    #[derive(Default)]
    struct References {
        binders: Vec<String>,
        free: Option<Error>,
        literal: Option<Span>,
    }
    impl TypecheckVisitMut<Lowered> for References {
        fn enter_type_binder(&mut self, param: &mut TypeParam, _: Span) {
            self.binders.push(param.name.clone());
        }
        fn exit_type_binder(&mut self, _: &mut TypeParam, _: Span) {
            self.binders.pop();
        }
        fn visit_type(&mut self, ty: &mut Type<Lowered>) {
            if self.free.is_none()
                && let Type::Path { segments, .. } = ty
                && let [head] = segments.as_slice()
                && ComptimeBuiltin::from_public_name(head.as_str())
                    .is_some_and(ComptimeBuiltin::is_type_name)
                && !self.binders.iter().any(|name| name == head.as_str())
            {
                self.free = Some(
                    Error::name_res(head.span, format!("unbound name `{head}`"))
                        .with_unresolved_name(head.as_str())
                        .requiring_current_fixes(),
                );
            }
            visit_mut::walk_type(self, ty);
        }
        fn visit_expr(&mut self, expr: &mut Expr<Lowered>) {
            if let Expr::ComptimeLiteral { meta, .. } = expr {
                self.literal.get_or_insert(meta.span);
            }
            visit_mut::walk_expr(self, expr);
        }
    }
    let mut references = References::default();
    references.visit_module(module);
    if let Some(error) = references.free {
        return Err(error);
    }
    if let Some(span) = references.literal {
        return Err(typecheck_full::missing_comptime_literal_import(
            module, span,
        ));
    }
    Ok(())
}

#[cfg(feature = "lsp")]
impl FullPipeline {
    #[allow(clippy::type_complexity)]
    pub(crate) fn lower_projected_package_named_for_lsp(
        modules: Vec<(PathBuf, Module<Surface>)>,
        package_file: Option<PackageFile<Surface>>,
        package_name: Option<&str>,
        mut is_cancelled: impl FnMut() -> bool,
    ) -> Result<
        Option<(
            Vec<(PathBuf, Module<Lowered>)>,
            Option<PackageFile<Lowered>>,
            LspSourceDeclarations,
        )>,
        LocatedError,
    > {
        let mut operator_uses = Vec::new();
        let lowered = lower_projected_package_named_observed(
            modules,
            package_file,
            package_name,
            Some(&mut operator_uses),
            |package_ops, block_scope, _| {
                Some(LspSourceDeclarations {
                    callables: package_ops
                        .try_resolved_callable_declarations(None, &mut is_cancelled)?,
                    blocks: block_scope.try_resolved_declarations(None, is_cancelled)?,
                    operator_uses: Vec::new(),
                })
            },
        )?;
        Ok(lowered.map(|(modules, package_file, mut declarations)| {
            declarations.operator_uses = operator_uses;
            (modules, package_file, declarations)
        }))
    }
}

pub(crate) struct FullModuleTypecheck {
    pub module: Module<Prime>,
    #[cfg(feature = "lsp")]
    pub elaborations: typecheck_full::Elaborations,
}

impl Pipeline for FullPipeline {
    type LoweredPhase = Lowered;
    type LoweringContext = FullLoweringContext;
    type ContractPhase = crate::pass::contract::Contract<Lowered>;

    fn lower_contract_module(
        module: Module<Surface>,
    ) -> Result<Module<Self::ContractPhase>, crate::error::Error> {
        crate::pass::contract::lower_module(
            module,
            |sig, ret| {
                let (sig, ret) = crate::pass::desugar::lower_contract_signature(sig, ret)?;
                label_elab::lower_contract_signature(sig, ret)
            },
            |declaration| {
                let mut lowered = Vec::new();
                for declaration in crate::pass::desugar::lower_contract_declaration(declaration)? {
                    lowered.extend(label_elab::lower_contract_declaration(declaration)?);
                }
                Ok(lowered)
            },
        )
    }

    const CACHE_TAG: &'static str = "prime-validated-alpha.";

    fn validate_source_package(
        package_root: &std::path::Path,
        has_manifest: bool,
        modules: &[(PathBuf, Module<Surface>)],
    ) -> Result<(), LocatedError> {
        crate::pass::surface_registry::validate_sources(
            package_root,
            modules,
            crate::file_kind::ModuleLayout::from_manifest(has_manifest),
        )
    }

    /// Lower a parsed Surface package to the Lowered phase that
    /// `typecheck_full::check_package` expects:
    ///
    /// 1. `op_fold` rewrites registered operator chains into ordinary calls.
    /// 2. `desugar_module` per regular module and `desugar_package_file` for
    ///    the optional package file perform the Surface → Desugared rewrite.
    /// 3. `label_elab::elaborate_package` over the desugared batch performs
    ///    Desugared → Lowered. Validates per-module labels, then
    ///    walks each module rewriting `Item::Labels` to minted
    ///    `Item::Newtype` declarations (or one `Item::TypeRecGroup` for a
    ///    recursive nominal scope) and preserving named aliases.
    ///
    /// Each desugar-pass error is wrapped as a `LocatedError`
    /// pointing at the offending file; label-elab already returns
    /// `LocatedError`. The ordered pass execution stops on its first returned
    /// error.
    fn lower_package_named(
        modules: Vec<(PathBuf, Module<Surface>)>,
        package_file: Option<PackageFile<Surface>>,
        package_name: Option<&str>,
    ) -> Result<
        (
            Vec<(PathBuf, Module<Lowered>)>,
            Option<PackageFile<Lowered>>,
        ),
        LocatedError,
    > {
        let package_root = crate::pass::surface_registry::inferred_package_root(&modules);
        crate::pass::surface_registry::validate_package(&package_root, &modules)?;
        Self::lower_projected_package_named(modules, package_file, package_name)
    }

    fn lower_projected_package_named(
        modules: Vec<(PathBuf, Module<Surface>)>,
        package_file: Option<PackageFile<Surface>>,
        package_name: Option<&str>,
    ) -> Result<
        (
            Vec<(PathBuf, Module<Lowered>)>,
            Option<PackageFile<Lowered>>,
        ),
        LocatedError,
    > {
        let (lowered, lowered_package_file, ()) = lower_projected_package_named_observed(
            modules,
            package_file,
            package_name,
            #[cfg(feature = "lsp")]
            None,
            |_, _, _| Some(()),
        )?
        .expect("the ordinary lowering observer cannot cancel");
        Ok((lowered, lowered_package_file))
    }

    fn lowering_context_named(
        modules: &[(PathBuf, Module<Surface>)],
        package_file: Option<&PackageFile<Surface>>,
        package_name: Option<&str>,
    ) -> Result<Self::LoweringContext, LocatedError> {
        let package_ops = op_fold::PackageOpScope::from_modules_named(modules, package_name)
            .map_err(|(file_path, error)| LocatedError { file_path, error })?;
        let literal_aliases = collect_package_literal_aliases(modules, package_name);
        let block_scope = crate::pass::surface_registry::PackageBlockScope::from_modules(modules)?;
        let mut desugared_summaries = Vec::with_capacity(modules.len());
        for (file_path, module) in modules {
            let desugared = lower_surface_module_summary(
                file_path.clone(),
                module.clone(),
                &package_ops,
                &block_scope,
                &literal_aliases,
                #[cfg(feature = "cli")]
                None,
            )?;
            desugared_summaries.push((file_path.clone(), desugared));
        }
        let label_tables = label_elab::PackageLabelTables::build(&desugared_summaries)?;
        let lowered_package_file = match package_file {
            None => None,
            Some(package_file) => {
                let folded =
                    op_fold::fold_package_file_in_package(package_file.clone(), &package_ops)
                        .map_err(|error| LocatedError {
                            file_path: PathBuf::from("<package-file>"),
                            error,
                        })?;
                let desugared = desugar_package_file(folded).map_err(|error| LocatedError {
                    file_path: PathBuf::from("<package-file>"),
                    error,
                })?;
                Some(
                    label_elab::elaborate_package_file(desugared).map_err(|error| {
                        LocatedError {
                            file_path: PathBuf::from("<package-file>"),
                            error,
                        }
                    })?,
                )
            }
        };
        Ok(FullLoweringContext {
            package_ops,
            block_scope,
            literal_aliases,
            label_tables,
            lowered_package_file,
        })
    }

    fn lower_module_with_context(
        context: &Self::LoweringContext,
        file_path: PathBuf,
        module: Module<Surface>,
        #[cfg(feature = "cli")] operator_uses: Option<
            &mut Vec<crate::scope_walk::ResolvedOperatorUse>,
        >,
    ) -> Result<Module<Self::LoweredPhase>, LocatedError> {
        let written = imports_comptime(&module);
        let desugared = lower_surface_module_summary(
            file_path.clone(),
            module,
            &context.package_ops,
            &context.block_scope,
            &context.literal_aliases,
            #[cfg(feature = "cli")]
            operator_uses,
        )?;
        context
            .label_tables
            .elaborate_module(desugared)
            .and_then(|mut module| {
                check_routed_comptime(&mut module, written)?;
                Ok(module)
            })
            .map_err(|error| LocatedError { file_path, error })
    }

    fn lowered_package_file_from_context(
        context: &Self::LoweringContext,
    ) -> Option<PackageFile<Self::LoweredPhase>> {
        context.lowered_package_file.clone()
    }

    /// Run the elaboration-aware typer on a `Package<Lowered>`.
    /// Returns the `Package<Prime>` produced by substituting recorded
    /// elaborations and validating the result with the standalone
    /// Kio' typer before any backend consumes it.
    fn typecheck(
        package: &Package<Lowered>,
    ) -> Result<crate::prime::typer::ValidatedPrimePackage, LocatedError> {
        typecheck_full::check_package(package)
    }

    fn typecheck_module(
        module_path: &str,
        entry: &ModuleEntry<Lowered>,
        package: &Package<Lowered>,
    ) -> Result<Module<Prime>, Vec<LocatedError>> {
        typecheck_module_collect_elaborations(module_path, entry, package).map(|typed| typed.module)
    }

    fn typecheck_module_with_interner(
        module_path: &str,
        entry: &ModuleEntry<Lowered>,
        package: &Package<Lowered>,
        type_interner: std::sync::Arc<crate::pass::typecheck_core::TypeInterner<Lowered>>,
    ) -> Result<Module<Prime>, Vec<LocatedError>> {
        typecheck_module_collect_elaborations_with_interner(
            module_path,
            entry,
            package,
            type_interner,
        )
        .map(|typed| typed.module)
    }

    fn typecheck_module_with_typecheck_scope(
        module_path: &str,
        entry: &ModuleEntry<Lowered>,
        package: &Package<Lowered>,
        typecheck_scope: std::sync::Arc<
            crate::pass::typecheck_core::PackageTypecheckScope<Lowered>,
        >,
    ) -> Result<Module<Prime>, Vec<LocatedError>> {
        typecheck_module_collect_elaborations_with_typecheck_scope(
            module_path,
            entry,
            package,
            typecheck_scope,
        )
        .map(|typed| typed.module)
    }

    fn typecheck_package_file(
        package: &Package<Lowered>,
    ) -> Result<Option<PackageFileEntry<Prime>>, LocatedError> {
        let Some(entry) = package.package_file() else {
            return Ok(None);
        };
        // The package file carries only the phase-independent `bridge`
        // glob list; its host-contract surface is validated in the
        // resolver (`Package::validate_bridge_contract`), so there is
        // nothing to typecheck here. Substitution still runs to lift the
        // package file into `Prime`, with an empty elaboration table.
        let elaborations = typecheck_full::Elaborations::new();
        Ok(Some(PackageFileEntry::<Prime> {
            file_path: entry.file_path.clone(),
            package_name: entry.package_name.clone(),
            package_file: crate::pass::substitute::substitute_package_file_with_pkg(
                &entry.package_file,
                &elaborations,
                &entry.package_name,
            ),
        }))
    }

    fn typecheck_aux_module(
        module: &Module<Lowered>,
        package: &Package<Lowered>,
        package_name: Option<&str>,
    ) -> Result<Module<Prime>, LocatedError> {
        crate::pipeline::assert_aux_module_outside_package(module, package);
        let package = crate::pass::alpha_normalize::normalize_package(package);
        let module = crate::pass::alpha_normalize::normalize_module(module);
        let typecheck_scope =
            crate::pass::typecheck_core::PackageTypecheckScope::fresh_for_normalized_module(
                &module,
                &package,
                std::sync::Arc::new(crate::pass::typecheck_core::TypeInterner::default()),
            );
        // Collect elaborations from typing the carrier module against
        // the consumer package (host + cross-module items in
        // scope), then substitute them into the carrier just as
        // `check_package` does for the package's own
        // modules. The carrier's module path (set by the workspace
        // driver to `<pkg>.<…>`) is the elaboration-keying namespace
        // shared by the typecheck and substitute walks.
        let mut elaborations = typecheck_full::Elaborations::new();
        let module_path =
            crate::pass::typecheck_core::module_path_key(module.module(), package_name);
        if let Err(errors) =
            crate::pass::typecheck_core::check_module_in_package_with_typecheck_scope_collect_errors(
                module.module(),
                package.package_file().map(|e| &e.package_file),
                package_name,
                Some(package.package()),
                &mut elaborations,
                typecheck_scope.clone(),
            )
        {
            let error = LocatedError::new(
                PathBuf::new(),
                errors
                    .into_iter()
                    .next()
                    .expect("collected auxiliary-module errors are non-empty"),
            );
            return Err(error);
        }
        let mut typed = crate::pass::substitute::substitute_normalized_module(
            module.module(),
            &elaborations,
            &module_path,
            module.presentation(),
        );
        crate::prime::canonical::canonicalize_module(&mut typed);
        crate::pass::alpha_normalize::erase_module_occurrences(&mut typed);
        Ok(typed)
    }
}

pub(crate) fn typecheck_module_collect_elaborations(
    module_path: &str,
    entry: &ModuleEntry<Lowered>,
    package: &Package<Lowered>,
) -> Result<FullModuleTypecheck, Vec<LocatedError>> {
    typecheck_module_collect_elaborations_with_interner(
        module_path,
        entry,
        package,
        std::sync::Arc::new(crate::pass::typecheck_core::TypeInterner::default()),
    )
}

pub(crate) fn typecheck_module_collect_elaborations_with_interner(
    module_path: &str,
    _entry: &ModuleEntry<Lowered>,
    package: &Package<Lowered>,
    type_interner: std::sync::Arc<crate::pass::typecheck_core::TypeInterner<Lowered>>,
) -> Result<FullModuleTypecheck, Vec<LocatedError>> {
    let normalized = crate::pass::alpha_normalize::normalize_package(package);
    let entry = normalized
        .package()
        .module(module_path)
        .expect("normalized package retains the selected module");
    let typecheck_scope =
        crate::pass::typecheck_core::PackageTypecheckScope::fresh_for_normalized_package(
            &normalized,
            type_interner,
        );
    typecheck_module_collect_elaborations_with_typecheck_scope(
        module_path,
        entry,
        normalized.package(),
        typecheck_scope,
    )
}

pub(crate) fn typecheck_module_collect_elaborations_with_typecheck_scope(
    module_path: &str,
    entry: &ModuleEntry<Lowered>,
    package: &Package<Lowered>,
    typecheck_scope: std::sync::Arc<crate::pass::typecheck_core::PackageTypecheckScope<Lowered>>,
) -> Result<FullModuleTypecheck, Vec<LocatedError>> {
    let mut elaborations =
        <Lowered as crate::pass::typecheck_core::DeclarationPhase>::new_elaborations(
            &typecheck_scope,
        );
    if let Err(errors) =
        crate::pass::typecheck_core::check_module_in_package_with_typecheck_scope_collect_errors(
            &entry.module,
            package.package_file().map(|e| &e.package_file),
            package.package_file().map(|e| e.package_name.as_str()),
            Some(package),
            &mut elaborations,
            typecheck_scope.clone(),
        )
    {
        let errors = errors
            .into_iter()
            .map(|error| LocatedError::new(entry.file_path.clone(), error))
            .collect::<Vec<_>>();
        return Err(errors);
    }
    elaborations.present_binder_names(typecheck_scope.alpha_presentation().clone());
    let mut module = crate::pass::substitute::substitute_normalized_module(
        &entry.module,
        &elaborations,
        module_path,
        typecheck_scope.alpha_presentation(),
    );
    crate::prime::canonical::canonicalize_module(&mut module);
    crate::pass::alpha_normalize::erase_module_occurrences(&mut module);
    Ok(FullModuleTypecheck {
        module,
        #[cfg(feature = "lsp")]
        elaborations,
    })
}

fn lower_surface_module_summary(
    file_path: PathBuf,
    mut module: Module<Surface>,
    package_ops: &op_fold::PackageOpScope,
    block_scope: &crate::pass::surface_registry::PackageBlockScope,
    literal_aliases: &PackageLiteralAliases,
    #[cfg(feature = "cli")] operator_uses: Option<&mut Vec<crate::scope_walk::ResolvedOperatorUse>>,
) -> Result<Module<Desugared>, LocatedError> {
    let macro_calls = crate::scope_walk::macro_calls(&module);
    op_fold::fold_module_observed(
        &mut module,
        package_ops,
        #[cfg(feature = "cli")]
        operator_uses,
    )
    .map_err(|error| LocatedError {
        file_path: file_path.clone(),
        error,
    })?;
    crate::pass::block_projection::project_module(&mut module, block_scope, &macro_calls).map_err(
        |error| LocatedError {
            file_path: file_path.clone(),
            error,
        },
    )?;
    desugar_module_with_imports(module, literal_aliases)
        .map_err(|error| LocatedError { file_path, error })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::{CallArg, Expr, Item};
    use crate::pass::parser::parse;
    use std::path::{Path, PathBuf};

    #[cfg(feature = "lsp")]
    #[test]
    fn operator_use_capture_is_complete_only_for_full_lsp_lowering() {
        let source = "mod main;
            fn combine(left: ., right: .) -> . { left }
            fn empty() -> . { () }
            op _ + _ { impl combine; };
            op_var [% %] { foldl combine empty; };
            fn run() -> . { [% () + (), () %] }";
        let modules = vec![(PathBuf::from("main.kio"), parse(source).unwrap())];
        let context = FullPipeline::lowering_context_named(&modules, None, None).unwrap();
        let focused = context
            .try_lsp_source_declarations(Some("main"), || false)
            .unwrap();
        assert!(focused.operator_uses.is_empty());
        assert_eq!(focused.callables.len(), 3);
        let (ordinary, ordinary_package_file) =
            FullPipeline::lower_projected_package_named(modules.clone(), None, None).unwrap();
        let (observed, observed_package_file, facts) =
            FullPipeline::lower_projected_package_named_for_lsp(
                modules.clone(),
                None,
                None,
                || false,
            )
            .unwrap()
            .unwrap();
        assert_eq!(observed, ordinary);
        assert_eq!(observed_package_file, ordinary_package_file);
        assert_eq!(facts.operator_uses.len(), 2);
        assert_eq!(facts.callables.len(), 3);
        let sites = facts
            .operator_uses
            .iter()
            .map(|use_| {
                assert_eq!(use_.source_module, "main");
                &source[use_.use_span.start as usize..use_.use_span.end as usize]
            })
            .collect::<Vec<_>>();
        assert_eq!(sites, ["() + ()", "[% () + (), () %]"]);
        assert!(
            FullPipeline::lower_projected_package_named_for_lsp(modules, None, None, || true)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn protected_call_heads_do_not_rename_public_parameters() {
        let source = r#"mod main;
import __comptime__;
pub fn target() { () }
pure fn expand(ct: __Comptime__, f: __Checked_term__, _input: __Checked_term__) -> __Checked_term__ {
  __term_call__(ct, __term_type__(ct, f), f, __term_unit__(ct))
}
macro selected : . -> . { captures target; impl expand }
pub fn replay(target: . -> .) { target(); selected() }
pure fn apply(_left: ., _right: .) { () }
op _ + _ { impl apply; };
fn invoke_body() { () }
/// Call the argument before adding.
pub fn invoke(apply: . -> .) { apply(); () + () }
pub fn unaffected(apply_n2: . -> .) { apply_n2() }
pub fn last[A][B](x: A)(x: B) -> B { x }
pub pure fn protect[A][B](apply: (first: A, _: B))(apply: (_: B, last: B)) -> A & B {
  () + ();
  (first, last)
}
pub fn staged[A](apply: A, _: A)()[B](final_value: B) -> A & B {
  () + ();
  (apply, final_value)
}
"#;
        let modules = vec![(PathBuf::from("main.kio"), parse(source).unwrap())];
        let (lowered, _) = FullPipeline::lower_package(modules, None).unwrap();
        let package = Package::build(Path::new(""), lowered, None).unwrap();
        let entry = package.module("main").unwrap();
        let single = FullPipeline::typecheck_module("main", entry, &package).unwrap();
        let whole = FullPipeline::typecheck(&package).unwrap();
        for module in [&single, whole.module("main").unwrap().module()] {
            let function = |name: &str| {
                module
                    .items
                    .iter()
                    .find_map(|item| match item {
                        Item::FnDef(def) if def.name == name => Some(def),
                        _ => None,
                    })
                    .unwrap()
            };
            for name in ["invoke", "replay", "protect", "staged"] {
                let public = function(name);
                assert!(public.vis.is_exported());
                assert_eq!(public.doc.is_some(), name == "invoke");
                assert_eq!(public.purity.is_pure(), name == "protect");
                let mut head = &public.body;
                while let Expr::Call { callee, .. } = head {
                    head = callee;
                }
                let Expr::Path { segments, .. } = head else {
                    panic!("{name} should call its private implementation");
                };
                let [path] = segments.as_slice() else {
                    panic!("expected a local function")
                };
                let private = function(&path.name);
                assert_eq!(private.vis, crate::ast::Visibility::Private);
                assert!(private.doc.is_none());
                assert_eq!(private.purity, public.purity);
                assert_ne!(private.name, "invoke_body");
                assert_eq!(public.sig.groups, private.sig.groups);
                if name == "staged" {
                    use crate::ast::{
                        SignatureGroupKind::{Type, Value},
                        Type as Ty,
                    };
                    assert_eq!(
                        public.sig.groups,
                        [
                            Type { len: 1 },
                            Value { len: 2 },
                            Value { len: 0 },
                            Type { len: 1 },
                            Value { len: 1 },
                        ]
                    );
                    let wildcard = public.sig.value_params().nth(1).unwrap();
                    assert_eq!(wildcard.name, "_");
                    assert!(
                        matches!(wildcard.ty.as_ref(), Some(Ty::Path { segments, .. })
                        if matches!(segments.as_slice(), [p] if p.as_str() == "A"))
                    );
                    let discarded = private.sig.value_params().nth(1).unwrap();
                    assert!(matches!(discarded.ty, Some(Ty::Unit { .. })));
                }
            }
            let parameter = |name: &str| {
                function(name)
                    .sig
                    .value_params()
                    .next()
                    .unwrap()
                    .name
                    .as_str()
            };
            assert_eq!(parameter("replay"), "target");
            assert_eq!(parameter("invoke"), "apply");
            assert_eq!(parameter("unaffected"), "apply_n2");
            assert_eq!(parameter("last"), "x");
            assert_eq!(parameter("protect"), "apply");
            assert_eq!(parameter("staged"), "apply");
            for item in &module.items {
                if let Item::FnDef(def) = item {
                    let mut seen = std::collections::HashSet::new();
                    for param in def.sig.value_params() {
                        assert!(
                            param.name == "_" || seen.insert(&param.name),
                            "duplicate parameter in {}",
                            def.name
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn nominal_alias_context_and_whole_package_lowering_emit_the_same_prime() {
        let modules = [
            ("origin", "mod origin; pub type { Foo: . };"),
            (
                "provider",
                "mod provider; import origin as o; pub type Bar = o.Foo;",
            ),
            (
                "consumer",
                "mod consumer; import provider as p; fn value() -> . { p.Bar.get(p.Bar.mk(())) }",
            ),
        ]
        .into_iter()
        .map(|(name, source)| (PathBuf::from(format!("{name}.kio")), parse(source).unwrap()))
        .collect::<Vec<_>>();
        let context = FullPipeline::lowering_context_named(&modules, None, None).unwrap();
        let contextual = modules
            .iter()
            .map(|(path, module)| {
                let lowered = FullPipeline::lower_module_with_context(
                    &context,
                    path.clone(),
                    module.clone(),
                    #[cfg(feature = "cli")]
                    None,
                )
                .unwrap();
                (path.clone(), lowered)
            })
            .collect();
        let (whole, _) = FullPipeline::lower_package(modules, None).unwrap();
        let emitted = |lowered| {
            let package = Package::build(Path::new(""), lowered, None).unwrap();
            let prime = FullPipeline::typecheck(&package).unwrap();
            ["origin", "provider", "consumer"]
                .map(|name| crate::backends::kio_prime::emit_module(prime.module(name).unwrap()))
        };
        assert_eq!(emitted(contextual), emitted(whole));
    }

    /// End-to-end test: parse a small Kio module, run it through
    /// `FullPipeline::lower_package` + `FullPipeline::typecheck`,
    /// confirm we get a `Package<Prime>` back. Exercises every
    /// step of the wrapped flow (desugar + label_elab + typer +
    /// substitute) through the trait-based entry points.
    #[test]
    fn full_pipeline_lowers_and_typechecks_a_small_module() {
        // Per `specs/package.md` § Module-name rules, the declared
        // segments equal the file's path relative to the package root.
        let source = r#"mod main;

fn id[A](x: A) -> A { x }
"#;
        let module = parse(source).expect("parse");
        let modules = vec![(PathBuf::from("main.kio"), module)];

        let (lowered_modules, lowered_package_file) =
            FullPipeline::lower_package(modules, None).expect("lower_package");
        assert_eq!(lowered_modules.len(), 1);
        assert!(lowered_package_file.is_none());

        let package = Package::build(Path::new(""), lowered_modules, None).expect("Package::build");
        let prime = FullPipeline::typecheck(&package).expect("typecheck");
        // `Package<Prime>` confirmed by the type returned;
        // the value's structure is exercised by the rest of the
        // typer's tests. Just confirm the module is present.
        assert!(prime.module("main").is_some());
    }

    #[test]
    fn finalized_module_names_match_cold_and_serialized_paths() {
        use crate::pass::visit_mut::{TypecheckVisitMut, TypecheckVisitPhase};
        #[derive(Default)]
        struct WrittenNames {
            binders: usize,
            written: usize,
        }
        impl<P: TypecheckVisitPhase> TypecheckVisitMut<P> for WrittenNames {
            fn enter_type_binder(
                &mut self,
                param: &mut crate::ast::TypeParam,
                _scope: crate::span::Span,
            ) {
                self.binders += 1;
                self.written += usize::from(param.written_name().is_some());
            }
        }
        let sources = [
            (
                "main",
                "mod main; fn make[A](value: A) -> [A] A -> A { .[X](x: X) { x } }",
            ),
            (
                "aux",
                "mod aux; fn make[B](value: B) -> [B] B -> B { .[Y](y: Y) { y } }",
            ),
        ];
        let modules = sources
            .into_iter()
            .map(|(name, source)| (PathBuf::from(format!("{name}.kio")), parse(source).unwrap()))
            .collect();
        let (mut modules, _) = FullPipeline::lower_package(modules, None).unwrap();
        let aux_index = modules
            .iter()
            .position(|(path, _)| path == Path::new("aux.kio"))
            .unwrap();
        let (_, aux) = modules.remove(aux_index);
        let package = Package::build(Path::new(""), modules, None).unwrap();
        let entry = package.module("main").unwrap();
        let mut original = WrittenNames::default();
        original.visit_module(&mut entry.module.clone());
        assert!(original.written >= 3);
        let typed = FullPipeline::typecheck_module("main", entry, &package).unwrap();
        let auxiliary = FullPipeline::typecheck_aux_module(&aux, &package, None).unwrap();
        let prime = FullPipeline::typecheck(&package).unwrap();
        for module in [
            typed,
            auxiliary,
            prime.module("main").unwrap().module().clone(),
        ] {
            let mut cold = WrittenNames::default();
            cold.visit_module(&mut module.clone());
            assert!(cold.binders > 0);
            assert_eq!(cold.written, 0);
            let bytes = postcard::to_allocvec(&module).unwrap();
            let mut warm: Module<Prime> = postcard::from_bytes(&bytes).unwrap();
            let mut cached = WrittenNames::default();
            cached.visit_module(&mut warm);
            assert_eq!(
                (cold.binders, cold.written),
                (cached.binders, cached.written)
            );
            assert_eq!(module, warm);
        }
    }

    fn has_expression_position_chain(e: &Expr<Prime>) -> bool {
        match e {
            Expr::Let { value, body, .. } | Expr::Seq { value, body, .. } => {
                matches!(value.as_ref(), Expr::Let { .. } | Expr::Seq { .. })
                    || has_expression_position_chain(value)
                    || has_expression_position_chain(body)
            }
            Expr::Call { callee, args, .. } => {
                matches!(callee.as_ref(), Expr::Let { .. } | Expr::Seq { .. })
                    || has_expression_position_chain(callee)
                    || args.iter().any(|arg| match arg {
                        CallArg::Value(value) => {
                            matches!(value, Expr::Let { .. } | Expr::Seq { .. })
                                || has_expression_position_chain(value)
                        }
                        CallArg::Type(_) => false,
                    })
            }
            Expr::FnExpr { body, .. } => has_expression_position_chain(body),
            _ => false,
        }
    }

    #[test]
    fn typed_module_cache_output_has_a_canonical_statement_spine() {
        let source = r#"mod main;

host type I32 role(i32);
host fn effect(value: I32) -> I32;

type { First: I32; Second: I32; };
type Pair = First & Second;

fn build(x: I32) -> Pair {
  let row = (First.mk(effect(x)), Second.mk(effect(x)));
  row
}
"#;
        let module = parse(source).expect("parse");
        let (mut lowered_modules, _) =
            FullPipeline::lower_package(vec![(PathBuf::from("main.kio"), module)], None)
                .expect("lower_package");
        let build = lowered_modules[0]
            .1
            .items
            .iter_mut()
            .find_map(|item| match item {
                Item::FnDef(def) if def.name == "build" => Some(def),
                _ => None,
            })
            .expect("lowered build function");
        // The cache boundary must hoist a valid expression-position chain.
        let nested = build.body.clone();
        let Expr::Let {
            value,
            body,
            occurrence,
            ..
        } = &mut build.body
        else {
            panic!("the fixture retains its row binding")
        };
        *occurrence = Default::default();
        let Expr::Path { occurrence, .. } = body.as_mut() else {
            panic!("the fixture returns its row binding")
        };
        *occurrence = Default::default();
        **value = nested;
        assert!(matches!(value.as_ref(), Expr::Let { .. }));
        let package = Package::build(Path::new(""), lowered_modules, None).expect("Package::build");
        package.resolve_imports().expect("resolve_imports");
        package
            .check_in_body_resolution()
            .expect("check_in_body_resolution");
        let entry = package.module("main").expect("main module");
        let typed =
            FullPipeline::typecheck_module("main", entry, &package).expect("typecheck_module");
        let body = typed
            .items
            .iter()
            .find_map(|item| match item {
                Item::FnDef(def) if def.name == "build" => Some(&def.body),
                _ => None,
            })
            .expect("build function");

        assert!(!has_expression_position_chain(body));
    }

    #[test]
    fn single_module_typecheck_accepts_a_logical_package_entry_clone() {
        let source = r#"mod main;

fn id[A](value: A) -> A { value }
"#;
        let module = parse(source).expect("parse");
        let (lowered_modules, _) =
            FullPipeline::lower_package(vec![(PathBuf::from("main.kio"), module)], None)
                .expect("lower_package");
        let package = Package::build(Path::new(""), lowered_modules, None).expect("Package::build");
        let entry = package.module("main").expect("main module").clone();

        FullPipeline::typecheck_module("main", &entry, &package)
            .expect("a logical entry clone remains a valid single-module input");
    }

    #[test]
    #[should_panic(expected = "must not be part of the package module set")]
    fn full_auxiliary_module_rejects_a_package_path_collision() {
        let module = parse("mod collision; fn id[A](value: A) -> A { value }").expect("parse");
        let (lowered_modules, _) =
            FullPipeline::lower_package(vec![(PathBuf::from("collision.kio"), module)], None)
                .expect("lower package");
        let package =
            Package::build(Path::new(""), lowered_modules, None).expect("build package shell");
        let carrier = package
            .module("collision")
            .expect("collision module")
            .module
            .clone();

        let _ = FullPipeline::typecheck_aux_module(&carrier, &package, None);
    }

    #[test]
    fn auxiliary_module_stages_imported_macro_from_bound_package() {
        let sources = [
            (
                "helpers.kio",
                r#"mod helpers;

import __comptime__;

pub pure fn keep(_ct: __Comptime__, value: __Checked_term__) -> __Checked_term__ { value }
"#,
            ),
            (
                "provider.kio",
                r#"mod provider;

import __comptime__;
import helpers {fn keep}

pure fn identity_impl(
    _ct: __Comptime__,
    _source: __Type__,
    value: __Checked_term__,
    _target: .,
) -> __Checked_term__ {
    keep(_ct, value)
}

pub macro identity : [Source] Source -> [Target] Target { impl identity_impl; };
"#,
            ),
            (
                "adapter.kio",
                r#"mod adapter;

import provider {macro identity}

type Expected = .;

fn adapt() -> . {
    let inferred = identity(());
    inferred
}

fn adapt_expected() -> Expected {
    identity(())
}
"#,
            ),
        ];
        let modules = sources
            .into_iter()
            .map(|(path, source)| {
                (
                    PathBuf::from(path),
                    parse(source).unwrap_or_else(|error| panic!("parse {path}: {error:?}")),
                )
            })
            .collect();
        let (mut lowered_modules, _) =
            FullPipeline::lower_package(modules, None).expect("lower_package");
        let adapter_index = lowered_modules
            .iter()
            .position(|(path, _)| path == Path::new("adapter.kio"))
            .expect("adapter module");
        let (_, adapter) = lowered_modules.remove(adapter_index);
        let package = Package::build(Path::new(""), lowered_modules, None).expect("Package::build");
        package.resolve_imports().expect("resolve package uses");
        package
            .check_in_body_resolution()
            .expect("resolve package bodies");

        FullPipeline::typecheck_aux_module(&adapter, &package, None)
            .expect("the auxiliary module may stage its imported package macro");
    }

    #[test]
    fn auxiliary_module_keeps_alias_owner_identity_outside_package_index() {
        let sources = [
            ("base.kio", "mod base; pub host type Value;"),
            ("wrong.kio", "mod wrong; pub host type Value;"),
            (
                "owner.kio",
                "mod owner; import base as base; pub type Exact = base.Value;",
            ),
            (
                "adapter.kio",
                "mod adapter;
                 import base {type Value}
                 import owner {type Exact}
                 import wrong as base;
                 fn witness(value: Value) -> Value {
                     .(item: Exact) -> Exact { item }(value)
                 }",
            ),
        ];
        let modules = sources
            .into_iter()
            .map(|(path, source)| {
                (
                    PathBuf::from(path),
                    parse(source).unwrap_or_else(|error| panic!("parse {path}: {error:?}")),
                )
            })
            .collect();
        let (mut lowered_modules, _) =
            FullPipeline::lower_package(modules, None).expect("lower package and adapter");
        let adapter_index = lowered_modules
            .iter()
            .position(|(path, _)| path == Path::new("adapter.kio"))
            .expect("adapter module");
        let (_, adapter) = lowered_modules.remove(adapter_index);
        let package = Package::build(Path::new(""), lowered_modules, None).expect("build package");
        package.resolve_imports().expect("resolve package uses");
        package
            .check_in_body_resolution()
            .expect("resolve package bodies");

        FullPipeline::typecheck_aux_module(&adapter, &package, None).expect(
            "the owner-qualified `base.Value` must not be re-read through adapter alias `base`",
        );
    }
}
