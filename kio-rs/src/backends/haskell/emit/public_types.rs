//! Names and imports for type fragments in exposed modules.
//! Declaration heads, expressions, pragmas and Haddock text are rendered separately.
use super::*;
use std::collections::BTreeSet;

struct PublicName {
    owner: String,
    module: String,
    leaf: String,
    retired: bool,
}

pub(super) struct PublicTypeNames<'a> {
    names: &'a HaskellNames,
    core_aliases: BTreeSet<String>,
    references: BTreeMap<String, PublicName>,
    local_prelude_names: BTreeMap<String, BTreeSet<String>>,
    imports: BTreeMap<String, String>,
}

impl<'a> PublicTypeNames<'a> {
    pub(super) fn new(
        names: &'a HaskellNames,
        package: &str,
        nominals: &[super::super::native::NativeNominal],
        owners: &BTreeSet<String>,
        host_types: &BTreeMap<String, Vec<&super::super::skin::HaskellHostType>>,
        rows: &BTreeMap<crate::backends::boundary_facade::QualifiedTypeName, super::rows::RowType>,
        core_aliases: Vec<String>,
    ) -> Self {
        let mut imports = BTreeMap::new();
        let core = names.fixed_module("core", "Internal.Core");
        imports.insert(core.clone(), format!("import {core}\n"));
        let mut references = BTreeMap::new();
        for owner in owners {
            let module = names.owner_module("export", package, owner);
            imports.insert(module.clone(), format!("import qualified {module}\n"));
        }
        for nominal in nominals.iter().filter(|n| n.is_public()) {
            let public = names.owner_module("export", package, &nominal.owner);
            let internal = names.owner_module("nominal", package, &nominal.owner);
            references.insert(
                format!("{internal}.{}", nominal.name),
                PublicName {
                    owner: public.clone(),
                    module: public,
                    leaf: nominal.name.clone(),
                    retired: nominal.visibility
                        == super::super::native::NominalVisibility::Retained,
                },
            );
        }
        for (owner, declarations) in host_types {
            let module = names.owner_module("host-types", package, owner);
            imports.insert(module.clone(), format!("import qualified {module}\n"));
            let capability = names.owner_module("host", package, owner);
            for declaration in declarations {
                references.insert(
                    declaration.assoc_name.clone(),
                    PublicName {
                        owner: capability.clone(),
                        retired: matches!(declaration.origin, crate::backends::boundary_facade::BoundaryHostBindingOrigin::Retained { .. }),
                        module: module.clone(),
                        leaf: super::super::layout::type_name(
                            &declaration.source_name,
                            &["Types", "Host"],
                        ),
                    },
                );
            }
        }
        // ModulePlan allocates each source owner once. Standard aliases have
        // mixed-case leaves, while source module components preserve underscores
        // and capitalize only their initial letter.
        for (package, module, alias) in names.standard_names.imports() {
            let previous = imports.insert(
                alias.to_owned(),
                format!("import qualified \"{package}\" {module} as {alias}\n"),
            );
            assert!(
                previous.is_none(),
                "standard import aliases are distinct from source owners"
            );
        }
        let mut local_prelude_names = BTreeMap::<String, BTreeSet<String>>::new();
        for (source, row) in rows {
            if matches!(
                row.name.as_str(),
                "Either" | "Monad" | "Bool" | "Num" | "Fractional"
            ) {
                let module =
                    names.owner_module("export", package, &source.module_segments().join("/"));
                local_prelude_names
                    .entry(module)
                    .or_default()
                    .insert(row.name.clone());
            }
        }
        Self {
            names,
            core_aliases: core_aliases.into_iter().collect(),
            references,
            local_prelude_names,
            imports,
        }
    }

    pub(super) fn in_module<'b>(&'b self, module: &'b str) -> ModuleTypes<'b> {
        ModuleTypes {
            catalog: self,
            module,
            imports: BTreeSet::new(),
            mentions_retired_type: false,
            shadowed_prelude: self.local_prelude_names.get(module),
        }
    }
}

pub(super) struct ModuleTypes<'a> {
    catalog: &'a PublicTypeNames<'a>,
    pub(super) module: &'a str,
    pub(super) imports: BTreeSet<String>,
    pub(super) mentions_retired_type: bool,
    shadowed_prelude: Option<&'a BTreeSet<String>>,
}

impl ModuleTypes<'_> {
    fn shadows(&self, name: &str) -> bool {
        self.shadowed_prelude
            .is_some_and(|names| names.contains(name))
    }

    pub(super) fn require(&mut self, module: &str) {
        if module != self.module && self.catalog.imports.contains_key(module) {
            self.imports.insert(module.to_owned());
        }
    }

    pub(super) fn write_imports(&self, out: &mut String) {
        for module in &self.imports {
            out.push_str(&self.catalog.imports[module]);
        }
    }

    pub(super) fn render(&mut self, mut fragment: &str, package_api: bool) -> String {
        let mut out = String::with_capacity(fragment.len());
        while let Some(start) = fragment.find(haskell_name_character) {
            out.push_str(&fragment[..start]);
            fragment = &fragment[start..];
            let end = fragment
                .find(|ch| !haskell_name_character(ch))
                .unwrap_or(fragment.len());
            let (token, rest) = fragment.split_at(end);
            self.write_type_name(&mut out, token, package_api);
            fragment = rest;
        }
        out.push_str(fragment);
        out
    }

    fn write_type_name(&mut self, out: &mut String, token: &str, package_api: bool) {
        let names = self.catalog.names;
        if package_api && token == names.handle {
            out.push_str("Root.Package");
        } else if package_api && token == names.host_types_ty {
            out.push_str("Root.HostTypes");
        } else if self.catalog.core_aliases.contains(token) {
            self.require(&names.fixed_module("core", "Internal.Core"));
            out.push_str(token);
        } else if let Some(reference) = self.catalog.references.get(token) {
            // A callback can expose a Core alias whose definition names a
            // retired type. Only the module writing that reference needs
            // the warning exemption.
            self.mentions_retired_type |= reference.retired;
            if reference.owner == self.module {
                out.push_str("OwnerTypes");
            } else {
                self.require(&reference.module);
                out.push_str(&reference.module);
            }
            out.push('.');
            out.push_str(&reference.leaf);
        } else if self.shadows(token) {
            self.require(&names.standard_names.prelude);
            out.push_str(&names.standard_names.prelude);
            out.push('.');
            out.push_str(token);
        } else {
            if let Some((module, leaf)) = token.rsplit_once('.') {
                if module == names.standard_names.prelude && leaf == "Either" && !self.shadows(leaf)
                {
                    out.push_str(leaf);
                    return;
                }
                self.require(module);
            }
            out.push_str(token);
        }
    }
}
