use super::*;

pub(super) fn check(w: &Workspace<'_>) -> Result {
    let ast = w.source("ast.rs")?;
    let resolve = w.source("pass/resolve.rs")?;
    let code = "#[derive(Clone, Debug, PartialEq, Eq)]\n".to_owned()
        + &definition(&ast, "pub enum Kind {")?
        + "impl Kind {\n"
        + &method(&ast, "pub fn arrow_chain(")?
        + "}\n"
        + "#[derive(Clone)]\n"
        + &definition(&resolve, "enum IdentityAliasNode {")?
        + section(&resolve, "type IdentityAliasKey =", "\n\n")?
        + "\n"
        + &definition(&resolve, "pub(crate) struct IdentityAliasNewtypeIndex {")?
        + "impl IdentityAliasNewtypeIndex {\n"
        + &methods(
            &resolve,
            &[
                "fn from_nodes(nodes:",
                "fn resolve_alias(",
                "pub(crate) fn terminal_key(",
            ],
        )?
        + "}\n";
    w.compare("members", "members", "index.rs", &code, &[])?;
    let code = definition(&ast, "pub enum Visibility {")?
        + "impl Visibility {\n"
        + &method(&ast, "pub fn is_exported(&self)")?
        + "}\n"
        + &definitions(
            &ast,
            &[
                "pub(crate) enum NewtypeHostSurface<'a, P: Phase> {",
                "impl<'a, P: Phase> NewtypeHostSurface<'a, P> {",
            ],
        )?
        + "impl<P: Phase> Newtype<P> {\n"
        + &methods(
            &ast,
            &[
                "pub(crate) fn is_host_exported(&self)",
                "pub(crate) fn host_surface(&self)",
            ],
        )?
        + "}\n"
        + &definitions(
            &resolve,
            &[
                "pub fn bridged_module_paths<P: Phase>(",
                "pub(crate) struct IndexedNewtypeHostSurface<'a, P: Phase> {",
                "pub(crate) fn public_newtype_host_surfaces<P: Phase>(",
                "pub(crate) fn glob_matches(",
                "fn glob_matches_at(",
            ],
        )?;
    w.compare("nominal", "nominal", "surface.rs", &code, &[])
}
