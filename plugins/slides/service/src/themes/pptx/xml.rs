//! A small element tree over quick-xml for reading Office Open XML parts.
//!
//! Names are local names (the prefix is dropped), as the readers here look for one element by its
//! name wherever the file bound the prefix; attributes of the relationships namespace are named
//! `r:<local>`. Text is not kept: no part read here needs it.

use quick_xml::events::{BytesStart, Event};
use quick_xml::name::PrefixDeclaration;
use quick_xml::{Reader, XmlVersion};
use skyde_service::Error;
use std::collections::HashMap;

/// One element: its local name, its attributes (local names, namespace declarations left out) and
/// its child elements in document order.
#[derive(Clone, Debug, Default)]
pub struct Node {
    /// The element's local name.
    pub name: String,
    /// The attributes as (local name, unescaped value).
    pub attrs: Vec<(String, String)>,
    /// The child elements.
    pub kids: Vec<Node>,
}

fn malformed(what: &str, defect: impl std::fmt::Display) -> Error {
    Error::refused(format!("malformed XML in {what}: {defect}"), 400)
}

/// The namespace of relationship ids; its attributes are named `r:<local>` in a `Node`, because
/// `id` alone would also match the plain `id` attribute (`<p:sldMasterId id="..." r:id="..."/>`).
const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn open(
    tag: &BytesStart<'_>,
    what: &str,
    prefixes: &mut HashMap<String, String>,
) -> Result<Node, Error> {
    let mut plain = Vec::new();
    for attribute in tag.attributes() {
        let attribute = attribute.map_err(|defect| malformed(what, defect))?;
        let value = attribute
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|defect| malformed(what, defect))?
            .into_owned();
        if let Some(PrefixDeclaration::Named(prefix)) = attribute.key.as_namespace_binding() {
            prefixes.insert(prefix.to_owned(), value);
        } else if attribute.key.as_namespace_binding().is_none() {
            plain.push((attribute.key, value));
        }
    }
    let attrs = plain
        .into_iter()
        .map(|(key, value)| {
            let local = key.local_name().as_ref().to_owned();
            let namespace = key.prefix().and_then(|p| prefixes.get(p.as_ref()));
            let name = if namespace.is_some_and(|uri| uri == RELATIONSHIPS) {
                format!("r:{local}")
            } else {
                local
            };
            (name, value)
        })
        .collect();
    let name = tag.local_name();
    Ok(Node {
        name: name.as_ref().to_owned(),
        attrs,
        kids: Vec::new(),
    })
}

impl Node {
    /// The root element of the XML document `bytes`; `what` names the part in the error.
    ///
    /// Entities other than the five predefined ones are refused, so nothing in a file is ever
    /// expanded or fetched.
    ///
    /// # Errors
    /// The bytes are not one well-formed XML element.
    pub fn parse(bytes: &[u8], what: &str) -> Result<Node, Error> {
        let mut reader = Reader::from_reader(bytes);
        let mut open_nodes: Vec<Node> = Vec::new();
        let mut root = None;
        let mut prefixes = HashMap::new();
        loop {
            let event = reader
                .read_event()
                .map_err(|defect| malformed(what, defect))?;
            match event {
                Event::Start(tag) => open_nodes.push(open(&tag, what, &mut prefixes)?),
                Event::Empty(tag) => {
                    let node = open(&tag, what, &mut prefixes)?;
                    match open_nodes.last_mut() {
                        Some(parent) => parent.kids.push(node),
                        None => root = Some(node),
                    }
                }
                Event::End(_) => {
                    let node = open_nodes
                        .pop()
                        .ok_or_else(|| malformed(what, "an end tag without a start"))?;
                    match open_nodes.last_mut() {
                        Some(parent) => parent.kids.push(node),
                        None => root = Some(node),
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
        root.ok_or_else(|| malformed(what, "no root element"))
    }

    /// The attribute `name`, when present.
    #[must_use]
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The first child called `name`.
    #[must_use]
    pub fn child(&self, name: &str) -> Option<&Node> {
        self.kids.iter().find(|kid| kid.name == name)
    }

    /// The children called `name`, in order.
    pub fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.kids.iter().filter(move |kid| kid.name == name)
    }

    /// The element reached by the child names of `path` (`"a/b/c"`), when all exist.
    #[must_use]
    pub fn at(&self, path: &str) -> Option<&Node> {
        path.split('/')
            .try_fold(self, |node, name| node.child(name))
    }

    /// Every element below this one (not this one), in document order.
    #[must_use]
    pub fn descendants(&self) -> Vec<&Node> {
        let mut found = Vec::new();
        let mut pending: Vec<&Node> = self.kids.iter().rev().collect();
        while let Some(node) = pending.pop() {
            found.push(node);
            pending.extend(node.kids.iter().rev());
        }
        found
    }

    /// The first element below this one called `name`, at any depth.
    #[must_use]
    pub fn descendant(&self, name: &str) -> Option<&Node> {
        self.descendants()
            .into_iter()
            .find(|node| node.name == name)
    }
}

/// `text` made safe for an XML text node or attribute: the five markup characters escaped and the
/// characters XML cannot carry (control characters other than tab, newline and return) dropped.
#[must_use]
pub fn escape(text: &str) -> String {
    let clean: String = text
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\t' | '\n' | '\r'))
        .collect();
    quick_xml::escape::escape(clean).into_owned()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    #[test]
    fn a_document_is_read_by_local_names_without_namespace_declarations() {
        let rels = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let xml = format!(
            r#"<p:a xmlns:p="u" p:k="1"><p:b/>
<p:c id="7" q:id="x" xmlns:q="{rels}"><p:b/></p:c></p:a>"#
        );
        let root = Node::parse(xml.as_bytes(), "t").unwrap();
        assert_eq!(root.attr("k"), Some("1"));
        assert_eq!(root.attrs.len(), 1);
        assert_eq!(root.at("c").unwrap().attr("id"), Some("7"));
        assert_eq!(root.at("c").unwrap().attr("r:id"), Some("x"));
        assert_eq!(root.descendants().len(), 3);
        assert_eq!(root.children("b").count(), 1);
    }

    #[test]
    fn an_unknown_entity_and_a_broken_document_are_refused_by_name() {
        let entity = Node::parse(b"<a k=\"&evil;\"/>", "part.xml").unwrap_err();
        assert!(format!("{entity:?}").contains("part.xml"));
        assert!(Node::parse(b"<a><b></a>", "part.xml").is_err());
        assert!(Node::parse(b"", "part.xml").is_err());
    }
}
