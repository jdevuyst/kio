//! `kio doc build` — the documentation-site renderer.
//!
//! Where [`super::validate`] and [`super::doc_comments`] *check*
//! Kiodoc content, this module *renders* it. `kio doc build` walks
//! the package the build block's `docs` field points at, builds a
//! [`site::Site`] model, and emits a navigable per-module
//! documentation site for each selected output.
//!
//! ## Pipeline
//!
//! 1. [`site::build_site`] walks the package's `.kio` modules, the
//!    `*.pkg.kio` file, and the markdown tree under `docs.md_src`,
//!    producing the [`site::Site`] model and a symbol index.
//! 2. For each page, [`rewrite::rewrite`] turns the Kiodoc
//!    directives and intra-doc links in every doc-comment / tutorial
//!    body into plain Markdown.
//! 3. The HTML emitter runs the rewritten Markdown through
//!    [`markdown::render_html`] and wraps it in the page skeleton +
//!    sidebar; the Markdown emitter writes the rewritten Markdown
//!    directly.
//!
//! See [`specs/kiodoc.md`](../../../../specs/kiodoc.md) § "Rendered
//! output" for the site structure, URL scheme, and anchor format.

pub mod assets;
mod highlight;
pub mod markdown;
pub mod rewrite;
pub mod scope;
pub mod site;

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

use crate::kiodoc::refs::collect_ref_overrides;
use crate::package_collection::{PackageFileError, find_package_file, parse_package_manifest};
use crate::path_display::DisplayPath;
use rewrite::DirectiveScope;
use site::{ItemSection, Site};

/// A failure during `kio doc build` rendering.
#[derive(Debug)]
pub enum RenderError {
    /// Building the site model failed.
    Site(site::SiteError),
    /// The renderer could not prepare or write the requested output.
    Io(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::Site(e) => write!(f, "{e}"),
            RenderError::Io(msg) => write!(f, "{msg}"),
        }
    }
}

/// Render the package rooted at `package_root` to a documentation
/// site. `md_dir` is the markdown source tree (the build block's
/// `docs.md_src`). When `html_out` is `Some`, an HTML site is written
/// there; when `md_out` is `Some`, a Markdown site is written there.
/// A manifest, when present, reserves the package's other destinations
/// and inputs even for a caller that chooses its own output paths.
pub fn build(
    package_root: &Path,
    md_dir: &Path,
    html_out: Option<&Path>,
    md_out: Option<&Path>,
) -> Result<(), RenderError> {
    let absolute =
        |path: &Path| std::path::absolute(path).map_err(|error| RenderError::Io(error.to_string()));
    let paths = crate::output_layout::DocPaths {
        md_src: absolute(md_dir)?,
        html_out: html_out.map(absolute).transpose()?,
        md_out: md_out.map(absolute).transpose()?,
    };
    let root = absolute(package_root)?;
    let manifest = read_manifest(&root)?;
    let block = manifest.as_ref().and_then(|m| m.package.build.as_ref());
    let layout =
        crate::output_layout::Layout::for_render(&root, block, &paths).map_err(RenderError::Io)?;
    let _admission = super::admit_docs(&layout, [&paths]).map_err(RenderError::Io)?;
    render_manifest(&root, &paths, manifest.as_ref(), None)
}

pub(super) struct Output<'a> {
    pub path: &'a Path,
    pub owner: crate::output_layout::Owner,
    format: Format,
}

pub(super) fn outputs<'a>(
    package: &'a str,
    paths: &'a crate::output_layout::DocPaths,
) -> impl Iterator<Item = Output<'a>> {
    [
        (paths.html_out.as_deref(), Format::Html, "HTML"),
        (paths.md_out.as_deref(), Format::Markdown, "Markdown"),
    ]
    .into_iter()
    .filter_map(move |(path, format, label)| {
        Some(Output {
            path: path?,
            format,
            owner: crate::output_layout::Owner::documentation(package, label),
        })
    })
}

pub(super) fn render_manifest(
    package_root: &Path,
    paths: &crate::output_layout::DocPaths,
    manifest: Option<&Manifest>,
    expected: Option<&crate::cmd::output_check::Generated>,
) -> Result<(), RenderError> {
    let md_dir = &paths.md_src;
    let site = site::build_with_manifest(
        package_root,
        md_dir,
        manifest.map(|m| m.package.name.as_str()),
        manifest.map(|m| &m.package),
    )
    .map_err(RenderError::Site)?;
    let selected = outputs(&site.package_name, paths).collect::<Vec<_>>();
    if expected.is_none() {
        for output in &selected {
            output.owner.inspect(output.path).map_err(RenderError::Io)?;
        }
    }
    for output in selected {
        let entry = crate::output_layout::output_entry(output.path).map_err(RenderError::Io)?;
        let out = SiteOutput {
            root: &entry,
            expected,
        };
        if expected.is_some() {
            out.write(
                &out.root
                    .join(crate::package_collection::DISCOVERY_SKIP_MARKER),
                output.owner.marker.as_bytes(),
            )?;
        } else {
            output.owner.prepare(out.root).map_err(RenderError::Io)?;
        }
        write_site(
            &site,
            md_dir,
            manifest.map(|m| m.source.as_str()),
            out,
            output.format,
        )?;
    }
    Ok(())
}

/// Output format selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Html,
    Markdown,
}

impl Format {
    /// The file extension produced pages carry.
    fn ext(self) -> &'static str {
        match self {
            Format::Html => ".html",
            Format::Markdown => ".md",
        }
    }
}

/// One entry in the navigation sidebar.
struct NavEntry {
    /// Display label.
    label: String,
    /// Page URL stem (no extension), relative to the site root.
    url_stem: String,
}

/// Write the whole site in one format under `out_dir`.
fn write_site(
    site: &Site,
    md_dir: &Path,
    package_file_source: Option<&str>,
    out: SiteOutput<'_>,
    format: Format,
) -> Result<(), RenderError> {
    out.directory(out.root)?;

    // Build the navigation model once — shared across every page.
    let nav = build_nav(site);
    let module_scopes = site
        .modules
        .iter()
        .map(|module| {
            (
                module.module_path.as_str(),
                scope::ModuleScope::from_module(module.module.clone()),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let boundary_scope = scope::PackageBoundaryScope::from_bridged_module_asts(
        package_file_source,
        site.modules
            .iter()
            .map(|module| (module.module_path.as_str(), &module.module)),
    );

    // Index page.
    let index_body = render_index(site, format);
    out.page(
        "index",
        &nav_wrap(&index_body, &nav, "index", format),
        format,
    )?;

    // Package-boundary page.
    if let Some(package_boundary) = &site.package_boundary {
        let body = render_item_page(
            "Package Boundary",
            &package_boundary.items,
            &site.index,
            &module_scopes,
            "package-boundary",
            format,
        );
        out.page(
            "package-boundary",
            &nav_wrap(&body, &nav, "package-boundary", format),
            format,
        )?;
    }

    // Per-module pages.
    for module in &site.modules {
        let scope = &module_scopes[module.module_path.as_str()];
        let body = render_module_page(module, &site.index, Some(scope), format);
        out.page(
            &module.url_stem,
            &nav_wrap(&body, &nav, &module.url_stem, format),
            format,
        )?;
    }

    // Tutorial / guide mirror tree.
    for tutorial in &site.tutorials {
        let body = render_tutorial_page(
            &tutorial.source,
            &tutorial.url_stem,
            &site.index,
            &boundary_scope,
            format,
        );
        out.page(
            &tutorial.url_stem,
            &nav_wrap(&body, &nav, &tutorial.url_stem, format),
            format,
        )?;
    }

    // HTML: ship the static assets (or the author's override).
    if format == Format::Html {
        out.assets(md_dir)?;
    }
    Ok(())
}

/// Build the navigation sidebar model from the site.
fn build_nav(site: &Site) -> Vec<NavSection> {
    let mut sections = Vec::new();

    let mut top = vec![NavEntry {
        label: "Index".to_owned(),
        url_stem: "index".to_owned(),
    }];
    if site.package_boundary.is_some() {
        top.push(NavEntry {
            label: "Package Boundary".to_owned(),
            url_stem: "package-boundary".to_owned(),
        });
    }
    sections.push(NavSection {
        title: None,
        entries: top,
    });

    if !site.modules.is_empty() {
        sections.push(NavSection {
            title: Some("Modules".to_owned()),
            entries: site
                .modules
                .iter()
                .map(|m| NavEntry {
                    label: m.module_path.clone(),
                    url_stem: m.url_stem.clone(),
                })
                .collect(),
        });
    }

    if !site.tutorials.is_empty() {
        sections.push(NavSection {
            title: Some("Guides".to_owned()),
            entries: site
                .tutorials
                .iter()
                .map(|t| NavEntry {
                    label: t.title.clone(),
                    url_stem: t.url_stem.clone(),
                })
                .collect(),
        });
    }

    sections
}

/// A titled group of navigation entries.
struct NavSection {
    title: Option<String>,
    entries: Vec<NavEntry>,
}

/// Compute the `../`-chain from a page at `url_stem` back to the
/// site root. A page at `a/b/c` is two directories deep, so the
/// prefix is `../../`.
fn url_prefix(url_stem: &str) -> String {
    let depth = url_stem.matches('/').count();
    "../".repeat(depth)
}

/// Both modes consume the same pages, built-in assets and author overrides.
struct SiteOutput<'a> {
    root: &'a Path,
    expected: Option<&'a crate::cmd::output_check::Generated>,
}

impl SiteOutput<'_> {
    fn directory(&self, path: &Path) -> Result<(), RenderError> {
        if self.expected.is_none() {
            fs::create_dir_all(path)
                .map_err(|e| RenderError::Io(format!("creating {}: {e}", path.display())))?;
        }
        Ok(())
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), RenderError> {
        if let Some(expected) = self.expected {
            expected.write(self.root, path, bytes);
        } else {
            fs::write(path, bytes)
                .map_err(|e| RenderError::Io(format!("writing {}: {e}", path.display())))?;
        }
        Ok(())
    }

    fn page(&self, url_stem: &str, content: &str, format: Format) -> Result<(), RenderError> {
        let path = self.root.join(format!("{url_stem}{}", format.ext()));
        if let Some(parent) = path.parent() {
            self.directory(parent)?;
        }
        self.write(&path, content.as_bytes())
    }

    fn assets(&self, md_dir: &Path) -> Result<(), RenderError> {
        let dst = self.root.join("_assets");
        self.directory(&dst)?;
        self.write(&dst.join("style.css"), assets::STYLE_CSS.as_bytes())?;
        self.write(&dst.join("nav.js"), assets::NAV_JS.as_bytes())?;
        let src = md_dir.join("_assets");
        if src.is_dir() {
            self.copy_assets(&src, &dst)?;
        }
        Ok(())
    }

    fn copy_assets(&self, src: &Path, dst: &Path) -> Result<(), RenderError> {
        let reading = |e| RenderError::Io(format!("reading {}: {e}", src.display()));
        use crate::output_layout::doc_inputs::{AssetWalk, assets};
        for path in assets(src, AssetWalk::Copy).map_err(reading)? {
            let relative = path
                .strip_prefix(src)
                .expect("asset walk stays below its root");
            let target = dst.join(relative);
            if path.is_dir() {
                self.directory(&target)?;
            } else if self.expected.is_some() {
                let bytes = fs::read(&path)
                    .map_err(|e| RenderError::Io(format!("reading {}: {e}", path.display())))?;
                self.write(&target, &bytes)?;
            } else {
                fs::copy(&path, &target)
                    .map_err(|e| RenderError::Io(format!("copying {}: {e}", path.display())))?;
            }
        }
        Ok(())
    }
}

pub(super) struct Manifest {
    pub(super) path: std::path::PathBuf,
    pub(super) source: String,
    pub(super) package: crate::ast::PackageFile,
}

pub(super) fn read_manifest(root: &Path) -> Result<Option<Manifest>, RenderError> {
    let path = match find_package_file(root) {
        Ok(path) => path,
        Err(PackageFileError::Missing) => return Ok(None),
        Err(PackageFileError::Multiple(_)) => {
            return Err(RenderError::Io(format!(
                "multiple package files at {}",
                DisplayPath(root)
            )));
        }
        Err(PackageFileError::Io(error)) => {
            return Err(RenderError::Io(format!(
                "cannot read {}: {error}",
                DisplayPath(root)
            )));
        }
    };
    read_manifest_file(&path).map(Some)
}

fn read_manifest_file(path: &Path) -> Result<Manifest, RenderError> {
    let source = fs::read_to_string(path)
        .map_err(|error| RenderError::Io(format!("cannot read {}: {error}", DisplayPath(path))))?;
    let package = parse_package_manifest(path, &source)
        .map_err(|error| {
            RenderError::Io(format!(
                "{}: {}",
                DisplayPath(path),
                error.into_located().error.diag().1
            ))
        })?
        .package_file;
    Ok(Manifest {
        path: path.to_owned(),
        source,
        package,
    })
}

// =========================================================================
// Page bodies — produced as a Markdown or HTML *body* fragment; the
// nav wrapper adds the skeleton.
// =========================================================================

/// Render the index page body.
fn render_index(site: &Site, format: Format) -> String {
    let mut md = String::new();
    md.push_str(&format!("# {} documentation\n\n", site.package_name));

    if !site.modules.is_empty() {
        md.push_str("## Modules\n\n");
        for module in &site.modules {
            let summary = module
                .module_doc
                .as_deref()
                .map(first_paragraph)
                .unwrap_or_default();
            let ext = format.ext();
            if summary.is_empty() {
                md.push_str(&format!(
                    "- [`{}`]({}{})\n",
                    module.module_path, module.url_stem, ext
                ));
            } else {
                md.push_str(&format!(
                    "- [`{}`]({}{}) — {}\n",
                    module.module_path, module.url_stem, ext, summary
                ));
            }
        }
        md.push('\n');
    }

    if site.package_boundary.is_some() {
        md.push_str("## Package surface\n\n");
        md.push_str(&format!(
            "- [Package Boundary](package-boundary{}) — the package's host and bridge items.\n\n",
            format.ext()
        ));
    }

    if !site.tutorials.is_empty() {
        md.push_str("## Guides\n\n");
        for tutorial in &site.tutorials {
            md.push_str(&format!(
                "- [{}]({}{})\n",
                tutorial.title,
                tutorial.url_stem,
                format.ext()
            ));
        }
        md.push('\n');
    }

    finish_body(&md, format)
}

/// Render a module's documentation page body.
fn render_module_page(
    module: &site::ModulePage,
    index: &site::SymbolIndex,
    scope: Option<&scope::ModuleScope>,
    format: Format,
) -> String {
    let prefix = url_prefix(&module.url_stem);
    let scope_dyn: Option<&dyn DirectiveScope> = scope.map(|s| s as &dyn DirectiveScope);
    let mut md = String::new();
    md.push_str(&format!("# Module `{}`\n\n", module.module_path));

    // The module-level doc-comment.
    if let Some(doc) = &module.module_doc {
        let overrides = collect_ref_overrides(doc);
        md.push_str(&rewrite_or_plain(
            doc, &prefix, format, index, scope_dyn, &overrides,
        ));
        md.push_str("\n\n");
    }

    let mut next_item = 0;
    for (before_item, doc) in &module.group_docs {
        render_item_sections(
            &mut md,
            &module.items[next_item..*before_item],
            &prefix,
            index,
            scope_dyn,
            format,
        );
        md.push_str("## Recursive group\n\n");
        let overrides = collect_ref_overrides(doc);
        md.push_str(&rewrite_or_plain(
            doc, &prefix, format, index, scope_dyn, &overrides,
        ));
        md.push_str("\n\n");
        next_item = *before_item;
    }
    render_item_sections(
        &mut md,
        &module.items[next_item..],
        &prefix,
        index,
        scope_dyn,
        format,
    );

    finish_body(&md, format)
}

/// Render an item-list page body.
fn render_item_page(
    title: &str,
    items: &[ItemSection],
    index: &site::SymbolIndex,
    scopes: &BTreeMap<&str, scope::ModuleScope>,
    url_stem: &str,
    format: Format,
) -> String {
    let prefix = url_prefix(url_stem);
    let mut md = format!("# {title}\n\n");
    for item in items {
        let scope = scopes
            .get(item.module_path.as_str())
            .expect("a boundary section retains its parsed module owner");
        render_item_sections(
            &mut md,
            std::slice::from_ref(item),
            &prefix,
            index,
            Some(scope),
            format,
        );
    }
    finish_body(&md, format)
}

/// Append each item section to `md`.
fn render_item_sections(
    md: &mut String,
    items: &[ItemSection],
    prefix: &str,
    index: &site::SymbolIndex,
    scope: Option<&dyn DirectiveScope>,
    format: Format,
) {
    for item in items {
        // The anchor is emitted as a raw HTML span for HTML output
        // (markdown headings get auto-ids, but a stable explicit id
        // is what the URL scheme promises); Markdown output uses an
        // HTML anchor too — GitHub honors it.
        md.push_str(&format!(
            "<h3 id=\"{}\"><code>{}</code> <span class=\"item-kind\">{}</span></h3>\n\n",
            item.anchor, item.name, item.kind
        ));
        md.push_str(&format!(
            "<pre class=\"sig\"><code>{}</code></pre>\n\n",
            markdown::highlight_kio_item_signature(&item.signature)
        ));
        if let Some(doc) = &item.doc {
            let overrides = collect_ref_overrides(doc);
            md.push_str(&rewrite_or_plain(
                doc, prefix, format, index, scope, &overrides,
            ));
            md.push_str("\n\n");
        }
    }
}

/// Render a tutorial / guide page body — the source markdown with
/// Kiodoc directives and intra-doc links rewritten.
fn render_tutorial_page(
    source: &str,
    url_stem: &str,
    index: &site::SymbolIndex,
    scope: &dyn DirectiveScope,
    format: Format,
) -> String {
    let prefix = url_prefix(url_stem);
    let overrides = collect_ref_overrides(source);
    if format == Format::Html {
        let rewritten =
            rewrite::rewrite_with_context(source, &prefix, format.ext(), index, scope, &overrides);
        markdown::render_html_with_context(&rewritten.text, None, &rewritten.source_tokens)
    } else {
        rewrite::rewrite(source, &prefix, format.ext(), index, scope, &overrides)
    }
}

/// Rewrite a doc-comment / prose fragment, tolerating a missing
/// scope (an unparseable module yields no scope — the directives
/// were already validated, so they pass through verbatim).
fn rewrite_or_plain(
    prose: &str,
    prefix: &str,
    format: Format,
    index: &site::SymbolIndex,
    scope: Option<&dyn DirectiveScope>,
    overrides: &HashSet<String>,
) -> String {
    if format == Format::Html
        && let Some(scope) = scope
    {
        let rewritten =
            rewrite::rewrite_with_context(prose, prefix, format.ext(), index, scope, overrides);
        let module = scope.module_source();
        return markdown::render_html_with_context(
            &rewritten.text,
            module.as_deref(),
            &rewritten.source_tokens,
        );
    }
    let rewritten = match scope {
        Some(s) => rewrite::rewrite(prose, prefix, format.ext(), index, s, overrides),
        None => {
            // No scope: still rewrite intra-doc links via a
            // resolve-nothing scope so `` [`name`] `` becomes a link.
            let empty = scope::PackageBoundaryScope::from_bridged_modules(None, std::iter::empty());
            rewrite::rewrite(prose, prefix, format.ext(), index, &empty, overrides)
        }
    };
    if format == Format::Html {
        let module = scope.and_then(|scope| scope.module_source());
        markdown::render_html_with_module(&rewritten, module.as_deref())
    } else {
        rewritten
    }
}

/// Finish a page body: for HTML, run the rewritten Markdown through
/// the HTML renderer; for Markdown, return it as-is.
fn finish_body(md: &str, format: Format) -> String {
    match format {
        Format::Html => markdown::render_html(md),
        Format::Markdown => md.to_owned(),
    }
}

/// The first paragraph of a markdown body — used as a module
/// summary on the index page. Stops at the first blank line.
fn first_paragraph(md: &str) -> String {
    let mut para = String::new();
    for line in md.lines() {
        if line.trim().is_empty() {
            if !para.is_empty() {
                break;
            }
            continue;
        }
        // Skip a leading heading line.
        if line.trim_start().starts_with('#') && para.is_empty() {
            continue;
        }
        if !para.is_empty() {
            para.push(' ');
        }
        para.push_str(line.trim());
    }
    para
}

// =========================================================================
// Navigation wrapper — wraps a page body in the format skeleton.
// =========================================================================

/// Wrap a rendered page body in the per-format skeleton + sidebar.
fn nav_wrap(body: &str, nav: &[NavSection], url_stem: &str, format: Format) -> String {
    match format {
        Format::Html => html_skeleton(body, nav, url_stem),
        Format::Markdown => md_skeleton(body, nav, url_stem),
    }
}

/// Assemble a complete HTML page.
fn html_skeleton(body: &str, nav: &[NavSection], url_stem: &str) -> String {
    let prefix = url_prefix(url_stem);
    let mut out = String::new();
    out.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n");
    out.push_str("<meta charset=\"utf-8\" />\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n");
    out.push_str(&format!(
        "<link rel=\"stylesheet\" href=\"{prefix}_assets/style.css\" />\n"
    ));
    out.push_str(&format!(
        "<script src=\"{prefix}_assets/nav.js\" defer></script>\n"
    ));
    out.push_str("<title>kio docs</title>\n</head>\n<body>\n");
    out.push_str("<div class=\"layout\">\n");
    out.push_str("<button class=\"toggle\">Menu</button>\n");
    out.push_str(&html_sidebar(nav, &prefix));
    out.push_str("<main>\n");
    out.push_str(body);
    out.push_str("</main>\n</div>\n</body>\n</html>\n");
    out
}

/// Render the HTML sidebar.
fn html_sidebar(nav: &[NavSection], prefix: &str) -> String {
    let mut out = String::from("<nav class=\"sidebar\">\n");
    for section in nav {
        if let Some(title) = &section.title {
            out.push_str(&format!("<h2>{}</h2>\n", markdown::escape_html(title)));
        }
        out.push_str("<ul>\n");
        for entry in &section.entries {
            out.push_str(&format!(
                "<li><a href=\"{}{}.html\">{}</a></li>\n",
                prefix,
                entry.url_stem,
                markdown::escape_html(&entry.label)
            ));
        }
        out.push_str("</ul>\n");
    }
    out.push_str("</nav>\n");
    out
}

/// Assemble a complete Markdown page — the sidebar is rendered as a
/// leading navigation list, since Markdown has no layout chrome.
fn md_skeleton(body: &str, nav: &[NavSection], url_stem: &str) -> String {
    let prefix = url_prefix(url_stem);
    let mut out = String::new();
    out.push_str("<!-- Navigation -->\n\n");
    for section in nav {
        if let Some(title) = &section.title {
            out.push_str(&format!("**{title}**\n\n"));
        }
        for entry in &section.entries {
            out.push_str(&format!(
                "- [{}]({}{}.md)\n",
                entry.label, prefix, entry.url_stem
            ));
        }
        out.push('\n');
    }
    out.push_str("---\n\n");
    out.push_str(body);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn direct_render_accepts_its_declared_destination_through_a_package_alias() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("app");
        fs::create_dir_all(root.join("guide")).unwrap();
        fs::write(root.join("guide/intro.md"), "# Hello\n").unwrap();
        fs::write(
            root.join("app.pkg.kio"),
            r#"pkg app; build { docs { md_src "guide"; html_out "site" } }"#,
        )
        .unwrap();
        let alias = temp.path().join("alias");
        std::os::unix::fs::symlink("app", &alias).unwrap();
        build(
            &alias,
            &alias.join("guide"),
            Some(&alias.join("site")),
            None,
        )
        .unwrap();
        assert!(root.join("site/intro.html").is_file());
    }

    #[test]
    fn direct_render_protects_the_source_and_other_outputs() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let source = root.join("guide");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("intro.md"), "# Authored\n").unwrap();
        let html = root.join("site");
        for markdown in [&source, &source.join("book"), &html.join("book")] {
            let result = build(root, &source, Some(&html), Some(markdown));
            assert!(
                matches!(result,Err(RenderError::Io(ref message)) if message.contains("overlap")),
                "{result:?}"
            );
            assert_eq!(fs::read(source.join("intro.md")).unwrap(), b"# Authored\n");
            assert!(!html.exists());
        }
        build(root, &source, Some(&html), None).unwrap();
        assert!(html.join("intro.html").is_file());
    }

    #[test]
    fn direct_render_protects_declared_trees_before_writing_either_format() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let source = root.join("guide");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("intro.md"), "# Authored\n").unwrap();
        fs::write(
            root.join("demo.pkg.kio"),
            r#"pkg demo;
build {
  cache "state";
  docs { md_src "guide"; support "examples" };
  target js { out "web/site"; baseline es2020 }
}
"#,
        )
        .unwrap();

        let html = root.join("web-pages");
        for conflict in [
            "web/site",
            "web/site/book",
            "web",
            "out/docs",
            "examples/book",
            "state/book",
        ] {
            let markdown = root.join(conflict);
            let result = build(root, &source, Some(&html), Some(&markdown));
            assert!(
                matches!(&result, Err(RenderError::Io(message)) if message.contains("overlap")),
                "{conflict}: {result:?}"
            );
            assert!(!html.exists() && !markdown.exists());
        }
        assert_eq!(fs::read(source.join("intro.md")).unwrap(), b"# Authored\n");

        let default_html = root.join("out/docs");
        build(root, &source, Some(&default_html), Some(&html)).unwrap();
        assert!(default_html.join("intro.html").is_file());
        assert!(html.join("intro.md").is_file());
    }

    #[test]
    fn direct_render_distinguishes_missing_and_invalid_manifests() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let source = root.join("guide");
        let html = root.join("site");
        fs::create_dir(&source).unwrap();
        fs::write(root.join("demo.pkg.kio"), "pkg other;").unwrap();
        assert!(build(root, &source, Some(&html), None).is_err());
        assert!(!html.exists());

        fs::write(root.join("demo.pkg.kio"), "pkg demo;").unwrap();
        fs::write(root.join("other.pkg.kio"), "pkg other;").unwrap();
        assert!(build(root, &source, Some(&html), None).is_err());
        assert!(!html.exists());
    }

    #[cfg(unix)]
    #[test]
    fn direct_render_cannot_reuse_a_destination_through_a_link_in_its_source() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let source = root.join("guide");
        fs::create_dir(&source).unwrap();
        fs::create_dir(root.join("site")).unwrap();
        fs::write(
            root.join("demo.pkg.kio"),
            r#"pkg demo; build { docs { md_src "guide"; html_out "site" } }"#,
        )
        .unwrap();
        let link = source.join("preview");
        std::os::unix::fs::symlink("../site", &link).unwrap();
        assert!(matches!(build(root, &source, Some(&link), None),
            Err(RenderError::Io(message)) if message.contains("overlap")));
        assert_eq!(fs::read_link(link).unwrap(), Path::new("../site"));
        assert_eq!(fs::read_dir(root.join("site")).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn direct_render_preserves_linked_pages_across_source_overrides() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let source = root.join("guide");
        let selected = root.join("alternate");
        let html = root.join("site");
        fs::write(
            root.join("demo.pkg.kio"),
            r#"pkg demo; build { docs { md_src "guide"; html_out "site" } }"#,
        )
        .unwrap();
        for dir in [&source, &selected] {
            fs::create_dir(dir).unwrap();
            fs::write(dir.join("intro.md"), "# Intro\n").unwrap();
        }
        build(root, &selected, Some(&html), None).unwrap();
        for dir in [&source, &selected] {
            let original = dir.join("intro.md");
            let copy = html.join("input");
            fs::rename(&original, &copy).unwrap();
            symlink(&copy, &original).unwrap();
            assert!(matches!(build(root,&selected,Some(&html), None),
                Err(RenderError::Io(message)) if message.contains("input")));
            assert_eq!(fs::read_to_string(&original).unwrap(), "# Intro\n");
            fs::remove_file(&original).unwrap();
            fs::rename(&copy, &original).unwrap();
        }
    }

    #[test]
    #[cfg(unix)]
    fn direct_render_protects_the_selected_path_to_the_declared_destination() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let source = root.join("guide");
        fs::create_dir(&source).unwrap();
        fs::create_dir(root.join("outside")).unwrap();
        fs::create_dir(root.join("book")).unwrap();
        fs::write(
            root.join("demo.pkg.kio"),
            r#"pkg demo; build { docs { md_src "guide"; html_out "outside/site"; md_out "book" } }"#,
        )
        .unwrap();
        std::os::unix::fs::symlink("../outside", root.join("book/link")).unwrap();
        let html = root.join("book/link/site");
        assert!(matches!(build(root, &source, Some(&html), None),
            Err(RenderError::Io(message)) if message.contains("overlap")));
        assert!(!html.exists() && root.join("book/link").is_symlink());
    }

    #[test]
    fn boundary_item_comments_keep_their_distinct_module_scopes() {
        let mut scopes = BTreeMap::new();
        let mut index = site::SymbolIndex::default();
        let mut items = Vec::new();
        for owner in ["api/left", "api/right"] {
            let source =
                format!("mod {owner}; fn helper() -> . {{ () }} pub fn value() -> . {{ () }}");
            let scope = scope::ModuleScope::from_source(&source).unwrap();
            let rewrite::LinkTarget::Exact(helper_anchor) = scope.link_target("helper") else {
                panic!("the actual module scope selects its private helper");
            };
            index.insert("helper", owner, &helper_anchor);
            let rewrite::LinkTarget::Exact(value_anchor) = scope.link_target("value") else {
                panic!("the actual module scope selects its public function");
            };
            items.push(ItemSection {
                name: "value".to_owned(),
                module_path: owner.to_owned(),
                anchor: value_anchor,
                kind: "fn",
                signature: "pub fn value() -> .".to_owned(),
                doc: Some("Uses [`helper`].".to_owned()),
            });
            scopes.insert(owner, scope);
        }
        for format in [Format::Html, Format::Markdown] {
            let body = render_item_page(
                "Boundary",
                &items,
                &index,
                &scopes,
                "package-boundary",
                format,
            );
            for owner in ["left", "right"] {
                let target = format!("api/{owner}{}#item-api_2f{owner}-helper", format.ext());
                assert_eq!(body.matches(&target).count(), 1, "{body}");
            }
        }
    }

    #[test]
    fn url_prefix_by_depth() {
        assert_eq!(url_prefix("index"), "");
        assert_eq!(url_prefix("pkg/main"), "../");
        assert_eq!(url_prefix("pkg/util/thing"), "../../");
    }

    #[test]
    fn first_paragraph_stops_at_blank() {
        assert_eq!(
            first_paragraph("# Title\n\nFirst para.\nStill first.\n\nSecond."),
            "First para. Still first."
        );
    }

    #[test]
    fn first_paragraph_skips_heading() {
        assert_eq!(first_paragraph("# Heading\nbody text"), "body text");
    }
}
