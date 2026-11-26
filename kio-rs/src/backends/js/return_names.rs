//! JavaScript property spelling for the shared returned-object plan.
use crate::backends::return_names::{ReturnNamePolicy, ReturnNameRole};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) use crate::backends::return_names::ReturnNames;

fn preferred(_: ReturnNameRole, source: &str) -> String {
    crate::backends::public_names::host_name_core(source)
}
fn family(name: &str) -> String {
    name.trim_end_matches('_').to_owned()
}
fn key(name: &str) -> String {
    name.to_owned()
}
fn fallback(name: &str, index: usize) -> Option<String> {
    Some(format!("{name}{}", "_".repeat(index + 1)))
}
fn reserved() -> BTreeMap<String, BTreeSet<String>> {
    BTreeMap::new()
}

pub(crate) const POLICY: ReturnNamePolicy = ReturnNamePolicy {
    preferred,
    family,
    key,
    fallback,
    reserved,
};

pub(crate) fn export_history<P>(
    package: &crate::pass::resolve::Package<P>,
    file: &crate::ast::SignatureFile<crate::ast::Surface>,
) -> crate::backends::return_names::ReturnNameHistory
where
    P: crate::pass::resolve::ExportContractPhase
        + crate::ast::Phase<FnPurity = crate::ast::Purity>
        + Clone,
{
    crate::backends::return_names::ReturnNameHistory::with_row_aliases(
        package,
        file,
        POLICY,
        crate::backends::boundary_facade::checked_epoch_named_row_aliases,
    )
}

#[cfg(feature = "cli")]
pub(crate) struct ReturnNameHistory(crate::backends::return_names::ReturnNameHistory);
#[cfg(feature = "cli")]
pub(crate) struct HostNameHistory(crate::backends::return_names::ReturnNameHistory);
#[cfg(feature = "cli")]
impl HostNameHistory {
    pub(crate) fn new<P>(
        package: &crate::pass::resolve::Package<P>,
        file: &crate::ast::SignatureFile<crate::ast::Surface>,
    ) -> Self
    where
        P: crate::pass::resolve::ExportContractPhase
            + crate::ast::Phase<FnPurity = crate::ast::Purity>
            + Clone,
    {
        Self(crate::backends::return_names::ReturnNameHistory::host_retained(package, file, POLICY))
    }
    pub(crate) fn observe(&mut self, generation: u32, epoch: crate::sig::SignatureEpoch<'_>) {
        self.0.observe(generation, epoch);
    }
    pub(crate) fn finish_checked(
        self,
    ) -> Result<Vec<crate::backends::public_names::PublicNameDelta>, String> {
        self.0.finish_checked()
    }
}
#[cfg(feature = "cli")]
impl ReturnNameHistory {
    pub(crate) fn new<P>(
        package: &crate::pass::resolve::Package<P>,
        file: &crate::ast::SignatureFile<crate::ast::Surface>,
    ) -> Self
    where
        P: crate::pass::resolve::ExportContractPhase
            + crate::ast::Phase<FnPurity = crate::ast::Purity>
            + Clone,
    {
        Self(export_history(package, file))
    }
    pub(crate) fn observe(&mut self, generation: u32, epoch: crate::sig::SignatureEpoch<'_>) {
        self.0.observe(generation, epoch);
    }
    pub(crate) fn finish(self) -> Vec<crate::backends::public_names::PublicNameDelta> {
        self.0.finish()
    }
}

pub(crate) struct ReplayedChangelog {
    pub(crate) sealed: (u32, crate::sig::ReplayedInterface),
    pub(crate) output_history: Vec<crate::backends::public_names::PublicNameDelta>,
    pub(crate) host_history: Vec<crate::backends::public_names::PublicNameDelta>,
}

pub(crate) fn replay_changelog(
    package: &crate::pass::resolve::Package<crate::ast::Routed>,
    source: &str,
) -> Result<ReplayedChangelog, String> {
    let package_name = package
        .package_file()
        .map(|file| file.package_name.as_str());
    let file = crate::pass::parser::parse_signature_file(source, package_name)
        .map_err(|error| format!("cannot parse signature changelog: {}", error.diag().1))?;
    let mut output = export_history(package, &file);
    let mut host =
        crate::backends::return_names::ReturnNameHistory::host_retained(package, &file, POLICY);
    let prefix = crate::sig::validate_signature_prefix_observed(&file, &mut |generation, epoch| {
        output.observe(generation, epoch);
        host.observe(generation, epoch);
    })
    .map_err(|error| format!("cannot replay signature changelog: {}", error.diag().1))?;
    prefix
        .validate(&file)
        .map_err(|error| format!("cannot replay signature changelog: {}", error.diag().1))?;
    Ok(ReplayedChangelog {
        sealed: (file.version.saturating_sub(1), prefix.sealed()),
        output_history: output.finish(),
        host_history: host.finish_checked()?,
    })
}
