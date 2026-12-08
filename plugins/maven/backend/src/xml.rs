//! A small XML reader for POM files: elements with their text and children. Attributes,
//! comments, processing instructions, the document type and namespaces prefixes are passed
//! over; the usual entities and CDATA sections are read as text. Broken markup ends the element
//! it is in rather than the whole read, so a POM being edited still gives what it can.

/// One element.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Element {
    /// The name without a namespace prefix.
    pub name: String,
    /// The element's own text, trimmed.
    pub text: String,
    pub children: Vec<Element>,
}

impl Element {
    /// The first child named `name`.
    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|c| c.name == name)
    }

    /// The children named `name`.
    pub fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// The text of the element at `path` below this one, if it has any.
    pub fn text_at(&self, path: &[&str]) -> Option<&str> {
        let mut current = self;
        for name in path {
            current = current.child(name)?;
        }
        (!current.text.is_empty()).then_some(current.text.as_str())
    }

    /// The element at `path` below this one.
    pub fn at(&self, path: &[&str]) -> Option<&Element> {
        let mut current = self;
        for name in path {
            current = current.child(name)?;
        }
        Some(current)
    }
}

fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let Some(end) = tail.find(';').filter(|&end| end <= 10) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let entity = &tail[1..end];
        let decoded = match entity {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|dec| dec.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn local_name(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// The root element of `text`, if it has one.
pub fn parse(text: &str) -> Option<Element> {
    // Open elements with the text gathered for each.
    let mut stack: Vec<(Element, String)> = Vec::new();
    let mut root: Option<Element> = None;
    let mut pos = 0;
    let close = |stack: &mut Vec<(Element, String)>, root: &mut Option<Element>| {
        if let Some((mut element, text)) = stack.pop() {
            element.text = text.trim().to_string();
            match stack.last_mut() {
                Some((parent, _)) => parent.children.push(element),
                None => {
                    if root.is_none() {
                        *root = Some(element);
                    }
                }
            }
        }
    };
    while pos < text.len() {
        let Some(offset) = text[pos..].find('<') else {
            break;
        };
        let at = pos + offset;
        if let Some((_, gathered)) = stack.last_mut() {
            gathered.push_str(&unescape(&text[pos..at]));
        }
        let rest = &text[at..];
        if rest.starts_with("<!--") {
            pos = rest.find("-->").map_or(text.len(), |end| at + end + 3);
        } else if let Some(cdata) = rest.strip_prefix("<![CDATA[") {
            let end = cdata.find("]]>").unwrap_or(cdata.len());
            if let Some((_, gathered)) = stack.last_mut() {
                gathered.push_str(&cdata[..end]);
            }
            pos = (at + 9 + end + 3).min(text.len());
        } else if rest.starts_with("<?") {
            pos = rest.find("?>").map_or(text.len(), |end| at + end + 2);
        } else if rest.starts_with("<!") {
            pos = rest.find('>').map_or(text.len(), |end| at + end + 1);
        } else if let Some(closing) = rest.strip_prefix("</") {
            let end = closing.find('>').unwrap_or(closing.len());
            let name = local_name(closing[..end].trim());
            // Close up to the matching element; a stray end tag is passed over.
            if let Some(depth) = stack.iter().rposition(|(e, _)| e.name == name) {
                while stack.len() > depth {
                    close(&mut stack, &mut root);
                }
            }
            pos = (at + 2 + end + 1).min(text.len());
        } else {
            let end = rest.find('>').unwrap_or(rest.len());
            let inner = &rest[1..end];
            let self_closing = inner.ends_with('/');
            let name_end = inner
                .find(|c: char| c.is_whitespace() || c == '/')
                .unwrap_or(inner.len());
            let name = local_name(&inner[..name_end]);
            pos = (at + end + 1).min(text.len());
            if name.is_empty() {
                continue;
            }
            stack.push((
                Element {
                    name: name.to_string(),
                    ..Element::default()
                },
                String::new(),
            ));
            if self_closing {
                close(&mut stack, &mut root);
            }
        }
    }
    while !stack.is_empty() {
        close(&mut stack, &mut root);
    }
    root
}

#[cfg(test)]
#[path = "xml_test.rs"]
mod tests;
