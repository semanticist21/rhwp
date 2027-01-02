//! 파일 안에 없는 그림으로 채운 테두리/배경과 그림 글머리표가 실제로 쓰이는지 본다.
//!
//! 저장기는 쓰지 않는 그림 파일은 빼면서 그 그림을 가리키는 header.xml 모양은 남긴다. 화면에 나오지 않는 그림을
//! 빠졌다고 알리면 온전한 문서가 덜 열린 문서로 보이므로, 쓰는 곳을 만났을 때만 알린다.

use std::collections::{HashMap, HashSet};

/// 모양 번호와 그 모양이 가리키는 파일 이름.
type Parts<'a> = HashMap<&'a str, Vec<String>>;

/// 파일 안에 없는 그림을 가리키는 테두리/배경과 글머리표.
#[derive(Default)]
pub(super) struct LostFills<'a> {
    fills: Parts<'a>,
    bullets: Parts<'a>,
}

/// `key`(` 이름=`) 뒤의 따옴표로 묶은 값.
fn attribute<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let rest = tag.split_once(key)?.1;
    let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    Some(rest[1..].split_once(quote)?.0)
}

/// 태그의 이름과 속성. 태그 뒤 본문 글은 뺀다.
fn tags(xml: &str) -> impl Iterator<Item = &str> {
    xml.split('<').filter_map(|tag| tag.split('>').next())
}

impl<'a> LostFills<'a> {
    /// header.xml에서 `absent` 그림을 가리키는 모양을 모은다.
    pub(super) fn find(header_xml: &'a str, absent: &[String]) -> Self {
        let absent: HashSet<&str> = absent.iter().map(String::as_str).collect();
        let mut lost = Self::default();
        let mut owner = None;
        for tag in tags(header_xml).filter(|_| !absent.is_empty()) {
            let name = tag.split(|c: char| c.is_ascii_whitespace()).next();
            match name.and_then(|name| name.rsplit(':').next()) {
                Some("borderFill") => owner = attribute(tag, " id=").map(|id| (id, false)),
                Some("bullet") => owner = attribute(tag, " id=").map(|id| (id, true)),
                Some("img" | "image") => {
                    let id = attribute(tag, "binaryItemIDRef=").filter(|&id| absent.contains(id));
                    if let (Some(id), Some((owner, bullet))) = (id, owner.take()) {
                        let shapes = if bullet {
                            &mut lost.bullets
                        } else {
                            &mut lost.fills
                        };
                        let parts = shapes.entry(owner).or_default();
                        parts.push(format!("BinData/{id}"));
                    }
                }
                _ => {}
            }
        }
        lost
    }

    /// `xml`이 쓰는 모양의 그림을 빠진 파일로 알린다.
    pub(super) fn report_used(&mut self, xml: &str) {
        for tag in tags(xml) {
            if self.fills.is_empty() && self.bullets.is_empty() {
                return;
            }
            let fill = attribute(tag, "borderFillIDRef=").and_then(|id| self.fills.remove(id));
            let bullet = (attribute(tag, " type=") == Some("BULLET"))
                .then(|| attribute(tag, " idRef="))
                .flatten()
                .and_then(|id| self.bullets.remove(id));
            for part in fill.into_iter().chain(bullet).flatten() {
                crate::parser::partial_read::mark_missing(&part, &"목록에도 파일 안에도 없다");
            }
        }
    }
}
