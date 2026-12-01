//! An Office Open XML package (a `.pptx` zip) read part by part: its relationships and its
//! content types, which is all the importer and the exporter need to find a part from another.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use skyde_service::Error;
use zip::ZipArchive;

use super::xml::Node;

/// The most bytes of one part read; a part that inflates beyond it is refused.
const MAX_PART: u64 = 50 * 1024 * 1024;

/// One relationship of a part: its id, its type URL and the name of the part it points at.
#[derive(Clone, Debug)]
pub struct Rel {
    /// The id the part's XML refers to (`rId1`).
    pub id: String,
    /// The relationship type URL (`.../relationships/slideMaster`).
    pub kind: String,
    /// The target part's name in the package (`ppt/slideMasters/slideMaster1.xml`).
    pub target: String,
}

/// A package held in memory.
pub struct Package {
    zip: ZipArchive<Cursor<Vec<u8>>>,
    defaults: HashMap<String, String>,
    overrides: HashMap<String, String>,
}

/// The name of the part a relationship in `source` reaches with `target`: absolute when it starts
/// with a slash, else relative to `source`'s folder, with `.` and `..` resolved.
fn resolve(source: &str, target: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if !target.starts_with('/') {
        parts.extend(source.split('/'));
        parts.pop();
    }
    for step in target.split('/') {
        match step {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            name => parts.push(name),
        }
    }
    parts.join("/")
}

/// The name of the relationships part of `source` (`""` is the package itself).
#[must_use]
pub fn rels_name(source: &str) -> String {
    match source.rsplit_once('/') {
        Some((folder, file)) => format!("{folder}/_rels/{file}.rels"),
        None => format!("_rels/{source}.rels"),
    }
}

impl Package {
    /// The package whose bytes are `bytes`.
    ///
    /// # Errors
    /// The bytes are not a zip, or have no readable `[Content_Types].xml`.
    pub fn open(bytes: Vec<u8>) -> Result<Package, Error> {
        let zip = ZipArchive::new(Cursor::new(bytes)).map_err(|defect| {
            Error::refused(format!("not an Office package (a zip): {defect}"), 400)
        })?;
        let mut package = Package {
            zip,
            defaults: HashMap::new(),
            overrides: HashMap::new(),
        };
        let types = package.xml("[Content_Types].xml")?;
        for entry in &types.kids {
            let Some(kind) = entry.attr("ContentType") else {
                continue;
            };
            if let Some(extension) = entry.attr("Extension") {
                package
                    .defaults
                    .insert(extension.to_lowercase(), kind.to_owned());
            } else if let Some(part) = entry.attr("PartName") {
                package
                    .overrides
                    .insert(part.trim_start_matches('/').to_owned(), kind.to_owned());
            }
        }
        Ok(package)
    }

    /// The bytes of the part `name`.
    ///
    /// # Errors
    /// The part is missing or inflates past the size limit.
    pub fn read(&mut self, name: &str) -> Result<Vec<u8>, Error> {
        let entry = self
            .zip
            .by_name(name)
            .map_err(|_| Error::refused(format!("the package has no part {name}"), 400))?;
        let mut bytes = Vec::new();
        entry
            .take(MAX_PART + 1)
            .read_to_end(&mut bytes)
            .map_err(|defect| Error::refused(format!("cannot read part {name}: {defect}"), 400))?;
        if bytes.len() as u64 > MAX_PART {
            return Err(Error::refused(
                format!("part {name} is larger than {} MB", MAX_PART >> 20),
                400,
            ));
        }
        Ok(bytes)
    }

    /// The XML of the part `name`, parsed.
    ///
    /// # Errors
    /// The part is missing or is not well-formed XML.
    pub fn xml(&mut self, name: &str) -> Result<Node, Error> {
        Node::parse(&self.read(name)?, name)
    }

    /// The internal relationships of the part `source` (`""` for the package); none when it has
    /// no relationships part.
    ///
    /// # Errors
    /// The relationships part is not well-formed XML.
    pub fn rels(&mut self, source: &str) -> Result<Vec<Rel>, Error> {
        let name = rels_name(source);
        if self.zip.by_name(&name).is_err() {
            return Ok(Vec::new());
        }
        let root = self.xml(&name)?;
        Ok(root
            .children("Relationship")
            .filter(|rel| rel.attr("TargetMode") != Some("External"))
            .filter_map(|rel| {
                Some(Rel {
                    id: rel.attr("Id")?.to_owned(),
                    kind: rel.attr("Type")?.to_owned(),
                    target: resolve(source, rel.attr("Target")?),
                })
            })
            .collect())
    }

    /// The content type of the part `name`: its override, else its extension's default, else
    /// `application/octet-stream`.
    #[must_use]
    pub fn content_type(&self, name: &str) -> String {
        let extension = name
            .rsplit_once('.')
            .map_or("", |(_, ext)| ext)
            .to_lowercase();
        self.overrides
            .get(name)
            .or_else(|| self.defaults.get(&extension))
            .cloned()
            .unwrap_or_else(|| "application/octet-stream".to_owned())
    }
}

impl Rel {
    /// True when the relationship's type URL ends in `/suffix` (`theme`, `image`, `slideMaster`).
    #[must_use]
    pub fn is(&self, suffix: &str) -> bool {
        self.kind.rsplit('/').next() == Some(suffix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_target_resolves_against_the_folder_of_its_source() {
        assert_eq!(
            resolve(
                "ppt/slideLayouts/slideLayout1.xml",
                "../slideMasters/slideMaster1.xml"
            ),
            "ppt/slideMasters/slideMaster1.xml"
        );
        assert_eq!(resolve("", "ppt/presentation.xml"), "ppt/presentation.xml");
        assert_eq!(
            resolve("ppt/presentation.xml", "/docProps/app.xml"),
            "docProps/app.xml"
        );
        assert_eq!(
            rels_name("ppt/presentation.xml"),
            "ppt/_rels/presentation.xml.rels"
        );
        assert_eq!(rels_name(""), "_rels/.rels");
    }
}
