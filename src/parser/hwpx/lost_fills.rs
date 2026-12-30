//! 파일 안에 없는 그림으로 채운 테두리/배경과 그림 글머리표가 실제로 쓰이는지 본다.
//!
//! 저장기는 쓰지 않는 그림 파일은 빼면서 그 그림을 가리키는 header.xml 모양은 남긴다. 화면에 나오지 않는 그림을
//! 빠졌다고 알리면 온전한 문서가 덜 열린 문서로 보이므로, 쓰는 곳을 만났을 때만 알린다.

use std::collections::{HashMap, HashSet};

#[derive(PartialEq, Eq, Hash)]
enum Shape<'a> {
    BorderFill(&'a str),
    Bullet(&'a str),
}

/// 파일 안에 없는 그림을 가리키는 모양과 그 파일 이름.
pub(super) struct LostFills<'a>(HashMap<Shape<'a>, Vec<String>>);

/// `key`(` 이름="`) 뒤의 값.
fn attribute<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    Some(tag.split_once(key)?.1.split_once('"')?.0)
}

impl<'a> LostFills<'a> {
    /// header.xml에서 `absent` 그림을 가리키는 모양을 모은다.
    pub(super) fn find(header_xml: &'a str, absent: &[String]) -> Self {
        let absent: HashSet<&str> = absent.iter().map(String::as_str).collect();
        let mut lost: HashMap<Shape, Vec<String>> = HashMap::new();
        let mut owner = None;
        for tag in header_xml.split('<').filter(|_| !absent.is_empty()) {
            let name = tag.split(|c: char| c.is_ascii_whitespace()).next();
            match name.and_then(|name| name.rsplit(':').next()) {
                Some("borderFill") => owner = attribute(tag, " id=\"").map(Shape::BorderFill),
                Some("bullet") => owner = attribute(tag, " id=\"").map(Shape::Bullet),
                Some("img" | "image") => {
                    let id = attribute(tag, "binaryItemIDRef=\"").filter(|&id| absent.contains(id));
                    if let (Some(id), Some(owner)) = (id, owner.take()) {
                        lost.entry(owner).or_default().push(format!("BinData/{id}"));
                    }
                }
                _ => {}
            }
        }
        Self(lost)
    }

    /// `xml`이 쓰는 모양의 그림을 빠진 파일로 알린다.
    pub(super) fn report_used(&mut self, xml: &str) {
        for tag in xml.split('<') {
            if self.0.is_empty() {
                return;
            }
            let fill = attribute(tag, "borderFillIDRef=\"").map(Shape::BorderFill);
            let bullet = (tag.contains("type=\"BULLET\""))
                .then(|| attribute(tag, " idRef=\""))
                .flatten()
                .map(Shape::Bullet);
            for shape in fill.into_iter().chain(bullet) {
                for part in self.0.remove(&shape).unwrap_or_default() {
                    crate::parser::partial_read::mark_missing(&part, &"목록에도 파일 안에도 없다");
                }
            }
        }
    }
}
