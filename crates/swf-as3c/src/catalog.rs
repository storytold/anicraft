//! Flex/AIR SWC `catalog.xml` generation and structural verification.

use std::collections::HashSet;

use crate::{Error, MAX_INPUT, valid_class};

pub const SWC_CATALOG_NS: &str = "http://www.adobe.com/flash/swccatalog/9";
const MAX_LINKAGE_ENTRIES: usize = 16_384;

/// A symbol linkage declaration used in `catalog.xml` and `.as` stub generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkageEntry {
    /// Fully-qualified AS3 class name (e.g. `com.example.Hero` or `Hero`).
    pub class: String,
    /// Optional base class name (defaults to `flash.display.MovieClip` when `None` or empty).
    pub base: Option<String>,
}

impl LinkageEntry {
    /// Creates a linkage entry extending `flash.display.MovieClip`.
    pub fn new(class: impl Into<String>) -> Self {
        Self { class: class.into(), base: None }
    }

    /// Creates a linkage entry with an explicit base class.
    pub fn with_base(class: impl Into<String>, base: impl Into<String>) -> Self {
        let base = base.into();
        let base = if base.trim().is_empty() { None } else { Some(base) };
        Self { class: class.into(), base }
    }

    pub fn effective_base(&self) -> &str {
        self.base.as_deref().map(str::trim).filter(|b| !b.is_empty()).unwrap_or("flash.display.MovieClip")
    }
}

/// A parsed `<script>` entry from a Flex/AIR SWC `catalog.xml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogScript {
    pub name: String,
    pub defs: Vec<String>,
    pub inherits: Vec<String>,
}

/// Converts a dotted AS3 class name (`com.example.Hero`) to SWC multiname syntax (`com.example:Hero`).
pub fn swc_multiname(class: &str) -> String {
    match class.rsplit_once('.') {
        Some((pkg, name)) => format!("{pkg}:{name}"),
        None => class.to_owned(),
    }
}

/// Converts a dotted AS3 class name (`com.example.Hero`) to a catalog `<script name>` (`com/example/Hero`).
pub fn script_path(class: &str) -> String {
    class.replace('.', "/")
}

/// Generates a Flex/AIR-compatible `catalog.xml` describing `library.swf` and its exported linkage classes.
pub fn catalog_xml(entries: &[LinkageEntry]) -> Result<Vec<u8>, Error> {
    if entries.len() > MAX_LINKAGE_ENTRIES {
        return Err(Error::Invalid("linkage class list exceeds limit".into()));
    }
    let mut seen = HashSet::with_capacity(entries.len());
    for entry in entries {
        if !valid_class(&entry.class) {
            return Err(Error::Invalid(format!("invalid linkage class name: {}", entry.class)));
        }
        if !seen.insert(entry.class.as_str()) {
            return Err(Error::Invalid(format!("duplicate linkage class name: {}", entry.class)));
        }
        let base = entry.effective_base();
        if !valid_class(base) {
            return Err(Error::Invalid(format!("invalid linkage base class name: {base}")));
        }
    }

    let mut w = craft_xml::Writer::pretty("  ");
    w.decl(false);
    w.tag("swc").attr("xmlns", SWC_CATALOG_NS).open();

    w.open("versions", &[]);
    w.tag("swc").attr("version", "1.2").empty();
    w.tag("flex").attr("version", "4.6.0").attr("build", "23201").attr("minimumSupportedVersion", "3.0.0").empty();
    w.close();

    w.open("features", &[]);
    w.empty("feature-script-deps", &[]);
    w.close();

    w.open("libraries", &[]);
    w.tag("library").attr("path", "library.swf").open();
    for entry in entries {
        let script_name = script_path(&entry.class);
        let def_id = swc_multiname(&entry.class);
        let base_id = swc_multiname(entry.effective_base());
        w.tag("script").attr("name", script_name).attr("mod", "0").open();
        w.tag("def").attr("id", def_id).empty();
        w.tag("dep").attr("id", base_id).attr("type", "i").empty();
        w.tag("dep").attr("id", "AS3").attr("type", "n").empty();
        w.close();
    }
    w.close();
    w.close();

    w.empty("files", &[]);
    w.close();

    let bytes = w.into_bytes();
    if bytes.len() > MAX_INPUT {
        return Err(Error::Invalid("generated catalog.xml exceeds size limit".into()));
    }
    Ok(bytes)
}

/// Parses and validates a Flex/AIR SWC `catalog.xml`, returning the scripts declared for `library.swf`.
pub fn parse_catalog_scripts(catalog: &[u8]) -> Result<Vec<CatalogScript>, Error> {
    let opts = craft_xml::Options {
        strict_end_tags: true,
        limits: craft_xml::Limits { max_input: MAX_INPUT, ..craft_xml::Limits::DEFAULT },
        ..craft_xml::Options::default()
    };
    let root = opts.parse(catalog).map_err(|e| Error::Invalid(format!("invalid catalog.xml: {e}")))?;
    if root.local() != "swc" {
        return Err(Error::Invalid("catalog.xml root element must be <swc>".into()));
    }
    if root.child(craft_xml::Local("versions")).is_none() {
        return Err(Error::Invalid("catalog.xml is missing <versions>".into()));
    }
    let libraries = root.child(craft_xml::Local("libraries")).ok_or_else(|| Error::Invalid("catalog.xml is missing <libraries>".into()))?;
    let library = libraries
        .children(craft_xml::Local("library"))
        .find(|el| el.attr("path") == Some("library.swf"))
        .ok_or_else(|| Error::Invalid("catalog.xml is missing <library path=\"library.swf\">".into()))?;

    let mut scripts = Vec::new();
    for script in library.children(craft_xml::Local("script")) {
        let name = script.attr("name").ok_or_else(|| Error::Invalid("catalog.xml <script> is missing name attribute".into()))?;
        let mut defs = Vec::new();
        for def in script.children(craft_xml::Local("def")) {
            let id = def.attr("id").ok_or_else(|| Error::Invalid("catalog.xml <def> is missing id attribute".into()))?;
            defs.push(id.to_owned());
        }
        let mut inherits = Vec::new();
        for dep in script.children(craft_xml::Local("dep")) {
            if dep.attr("type") == Some("i")
                && let Some(id) = dep.attr("id")
            {
                inherits.push(id.to_owned());
            }
        }
        scripts.push(CatalogScript { name: name.to_owned(), defs, inherits });
    }
    Ok(scripts)
}
