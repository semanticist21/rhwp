//! 한글 XML 양식의 입력 상자는 Instance의 절대 위치와 양식 노드 번호를 함께 가진다.
use roxmltree::{Document, Node};
use std::ops::Range;

#[derive(Clone, Debug)]
pub(super) struct Binding<'a> {
    pub id: u32,
    pub path: Vec<usize>,
    prefix: &'a str,
    tail: &'a str,
}

impl<'a> Binding<'a> {
    pub fn xml_set(command: &'a str) -> Option<&'a str> {
        // 누름틀은 XML 앞에 안내문 집합이 있다. 안내문 안의 같은 문자열은 헤더가 아니다.
        let mut xml = command;
        while !xml.starts_with("XML:set:") {
            let (_, payload) = xml.split_once(":set:")?;
            let (count, payload) = payload.split_once(':')?;
            let mut remaining = count.parse::<usize>().ok()?;
            let mut chars = payload.chars();
            while remaining > 0 {
                remaining = remaining.checked_sub(chars.next()?.len_utf16())?;
            }
            xml = chars.as_str().trim_start_matches(' ');
        }
        Some(xml)
    }

    pub fn parse(command: &'a str) -> Option<Self> {
        let xml = Self::xml_set(command)?;
        let prefix = &command[..command.len() - xml.len()];
        let (length, rest) = xml.strip_prefix("XML:set:")?.split_once(':')?;
        let length: usize = length.parse().ok()?;
        // 이 집합의 식별자와 절대 위치는 ASCII다. 뒤의 도움말은 임의의 유니코드다.
        let set = rest.get(..length)?;
        let tail = rest.get(length..)?;
        let (id, xpath) = set
            .strip_prefix("XNodeID:uint:")?
            .split_once(" XPath:wstring:")?;
        let (length, xpath) = xpath.split_once(':')?;
        let xpath = xpath.strip_suffix(' ')?;
        if xpath.len() != length.parse::<usize>().ok()? {
            return None;
        }
        let mut parts = xpath.split('/');
        if !parts.next()?.is_empty() || parts.next()? != "XMLELEMENT" {
            return None;
        }
        let path = parts
            .map(|s| position(s, "XMLELEMENT"))
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            id: id.parse().ok()?,
            path,
            prefix,
            tail,
        })
    }

    pub fn command(&self, id: u32, path: &[usize]) -> String {
        let mut xpath = String::from("/XMLELEMENT");
        for i in path {
            xpath.push_str(&format!("/XMLELEMENT[position()={i}]"));
        }
        let set = format!("XNodeID:uint:{id} XPath:wstring:{}:{xpath} ", xpath.len());
        format!("{}XML:set:{}:{set}{}", self.prefix, set.len(), self.tail)
    }
}

fn position(s: &str, name: &str) -> Option<usize> {
    let n = s
        .strip_prefix(name)?
        .strip_prefix("[position()=")?
        .strip_suffix(']')?
        .parse()
        .ok()?;
    (n > 0).then_some(n)
}

const XSD: &str = "http://www.w3.org/2001/XMLSchema";
const HWP: &str = "http://www.haansoft.com/HWP";

fn schema_node<'a>(schema: &'a Document, path: &str) -> Option<Node<'a, 'a>> {
    let mut n = schema.root_element();
    let mut parts = path.split('/');
    if !parts.next()?.is_empty()
        || parts.next()?.split_once(':')?.1 != "schema"
        || !n.has_tag_name((XSD, "schema"))
    {
        return None;
    }
    for part in parts {
        let (_, local) = part.split_once(':')?;
        let (name, _) = local.split_once('[')?;
        n = n
            .children()
            .filter(|c| c.has_tag_name((XSD, name)))
            .nth(position(local, name)? - 1)?;
    }
    Some(n)
}

pub(super) struct Group {
    pub path: Vec<usize>,
    pub range: Range<usize>,
    pub leaves: Vec<Vec<usize>>,
    pub count: usize,
    pub min: usize,
    pub max: usize,
}

impl Group {
    pub fn find(schema: &str, instance: &str, path: &[usize]) -> Option<Self> {
        let schema = Document::parse(schema).ok()?;
        let instance = Document::parse(instance).ok()?;
        let mut node = instance.root_element();
        if !node.has_tag_name("XMLELEMENT") {
            return None;
        }
        for &idx in path {
            node = node
                .children()
                .filter(|n| n.has_tag_name("XMLELEMENT"))
                .nth(idx.checked_sub(1)?)?;
        }
        for (back, group) in node.ancestors().enumerate().skip(1) {
            let xpath = group.attribute("SchemaXPath")?;
            let definition = schema_node(&schema, xpath)?;
            let Some(info) = definition.attribute((HWP, "FieldInfo")) else {
                continue;
            };
            if !info
                .split_whitespace()
                .any(|v| v == "NextGroupDirection:int:1")
            {
                return None;
            }
            let min = definition
                .attribute("minOccurs")
                .unwrap_or("1")
                .parse()
                .ok()?;
            let max = match definition.attribute("maxOccurs").unwrap_or("1") {
                "unbounded" => usize::MAX,
                n => n.parse().ok()?,
            };
            if max <= 1 {
                continue;
            }
            if definition.attribute("name") != group.attribute("Name") {
                return None;
            }
            let count = group
                .parent()?
                .children()
                .filter(|v| {
                    v.has_tag_name("XMLELEMENT") && v.attribute("SchemaXPath") == Some(xpath)
                })
                .count();
            let prefix = path.get(..path.len().checked_sub(back)?)?.to_vec();
            if prefix.is_empty() {
                return None;
            }
            // 원본에 있는 모든 하위 필드가 표의 한 행과 정확히 일치하는지 호출자가 검사한다.
            let mut leaves = Vec::new();
            let mut stack = vec![(group, prefix.clone())];
            while let Some((n, here)) = stack.pop() {
                let mut children = n
                    .children()
                    .filter(|c| c.has_tag_name("XMLELEMENT"))
                    .peekable();
                if children.peek().is_none() {
                    leaves.push(here);
                    continue;
                }
                for (index, child) in children.enumerate() {
                    let mut sub = here.clone();
                    sub.push(index + 1);
                    stack.push((child, sub));
                }
            }
            return Some(Self {
                path: prefix,
                range: group.range(),
                leaves,
                count,
                min,
                max,
            });
        }
        None
    }

    pub fn shifted(&self, path: &[usize], repeat: bool) -> Option<Vec<usize>> {
        let i = self.path.len() - 1;
        if path.len() <= i || self.path[..i] != path[..i] || path[i] <= self.path[i] {
            return None;
        }
        let mut next = path.to_vec();
        next[i] = if repeat {
            next[i].checked_add(1)?
        } else {
            next[i] - 1
        };
        Some(next)
    }
}
