//! content.hpf가 적은 경로와 ZIP에 실제로 든 엔트리를 맞춘다.
//!
//! 다른 프로그램이 만들거나 다시 묶은 HWPX는 목록의 경로와 엔트리 이름이 어긋난다. 본문이 파일 안에 있으면
//! 찾아 열고, 정말 없으면 어느 파일이 없는지 돌려준다. 경로는 믿을 수 없는 입력이라 ZIP 안의 이름과
//! 견주기만 하고, 두 엔트리가 똑같이 맞으면 어느 쪽도 고르지 않는다.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::content::PackageInfo;

/// 구분자와 `.`·`..`을 정리한 경로. `..`은 패키지 맨 위를 넘지 못한다.
fn clean(path: &str) -> String {
    let path = path.replace('\\', "/");
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

fn normal(path: &str) -> String {
    clean(path).to_ascii_lowercase()
}

/// 두 엔트리 경로가 구분자·대소문자·앞 `/`·`./` 표기만 다른가.
pub(super) fn same_entry_path(name: &str, path: &str) -> bool {
    !name.is_empty() && normal(name) == normal(path)
}

/// `Contents/section<번호>.xml`의 번호. `section_0.xml`처럼 번호 앞을 띄운 이름도 받는다.
pub(super) fn section_number(name: &str) -> Option<u32> {
    let name = normal(name);
    let number = name
        .strip_prefix("contents/section")?
        .strip_suffix(".xml")?;
    let number = number.strip_prefix(['_', '-', ' ']).unwrap_or(number);
    number
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| number.parse().ok())?
}

/// 패키지가 폴더 하나에 통째로 들었으면 엔트리 이름에서 그 폴더를 떼고, 폴더 밖 엔트리는 빈 이름으로 둔다.
pub(super) fn strip_package_folder(names: &mut [String]) -> bool {
    let folders: HashSet<String> = names
        .iter()
        .filter_map(|name| {
            let name = normal(name);
            let at = name.rfind("contents/")?;
            let (folder, part) = name.split_at(at);
            ((folder.is_empty() || folder.ends_with('/'))
                && (part == "contents/content.hpf" || section_number(part).is_some()))
            .then(|| folder.to_owned())
        })
        .collect();
    let mut folders = folders.into_iter();
    let (Some(folder), None) = (folders.next(), folders.next()) else {
        return false;
    };
    if folder.is_empty() {
        return false;
    }
    for name in names {
        let path = clean(name);
        *name = if path.to_ascii_lowercase().starts_with(&folder) {
            path[folder.len()..].to_owned()
        } else {
            String::new()
        };
    }
    true
}

fn percent_decoded(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%')
            .then(|| std::str::from_utf8(bytes.get(at + 1..at + 3)?).ok())
            .flatten()
            .filter(|hex| hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// ZIP에 든 엔트리의 이름표. 표기만 다른 이름이 둘 이상이면 `None`을 담아 고르지 않는다.
pub(super) struct Entries {
    exact: HashSet<String>,
    by_path: HashMap<String, Option<String>>,
    by_file: HashMap<String, Option<String>>,
}

impl Entries {
    pub(super) fn new(names: Vec<String>) -> Self {
        let mut by_path = HashMap::new();
        let mut by_file = HashMap::new();
        for name in names.iter().filter(|name| !name.is_empty()) {
            let path = normal(name);
            let file = path.rsplit('/').next().unwrap_or_default().to_owned();
            for (map, key) in [(&mut by_path, path), (&mut by_file, file)] {
                map.entry(key)
                    .and_modify(|found| *found = None)
                    .or_insert_with(|| Some(name.clone()));
            }
        }
        Self {
            exact: names.into_iter().filter(|name| !name.is_empty()).collect(),
            by_path,
            by_file,
        }
    }

    /// 목록의 경로가 가리키는 엔트리 이름. 적힌 그대로, 표기 차이, 퍼센트 인코딩, `Contents/` 기준,
    /// 파일 이름 차례로 찾는다.
    pub(super) fn resolve(&self, href: &str) -> Option<String> {
        if self.exact.contains(href) {
            return Some(href.to_owned());
        }
        let decoded = percent_decoded(href);
        let relative = normal(&format!("Contents/{decoded}"));
        for path in [&normal(href), &normal(&decoded), &relative] {
            if let Some(found) = self.by_path.get(path) {
                return found.clone();
            }
        }
        self.by_file
            .get(relative.rsplit('/').next().unwrap_or_default())
            .cloned()
            .flatten()
    }

    /// 구역 말고 목록에 있는 파일의 경로를 실제 엔트리 이름으로 바꾼다. 없는 파일은 적힌 대로 둔다.
    pub(super) fn match_parts(&self, info: &mut PackageInfo) {
        let bin_data = info
            .bin_data_items
            .iter_mut()
            .filter(|item| item.is_embedded || super::is_internal_ole_package_item(item));
        for href in bin_data
            .chain(&mut info.master_page_items)
            .map(|item| &mut item.href)
            .chain(info.section_master_page_files.iter_mut().flatten())
            .chain(info.template_parts.iter_mut().map(|(_, href)| href))
        {
            if let Some(name) = self.resolve(href) {
                *href = name;
            }
        }
    }

    /// 구역 목록을 실제 엔트리로 바꾸고, 파일 안에 없는 구역의 이름을 돌려준다.
    ///
    /// 한/글은 header.xml `secCnt`(`declared`)만큼 앞 구역만 읽으므로 그 뒤 항목은 버린다. 목록에 있는
    /// 구역이 없거나 목록이 `secCnt`보다 짧으면 목록에 없는 본문 파일까지 번호 순서로 연다.
    pub(super) fn match_sections(
        &self,
        info: &mut PackageInfo,
        declared: Option<usize>,
    ) -> Vec<String> {
        let declared = declared.filter(|&count| count >= 1);
        let listed = std::mem::take(&mut info.section_files);
        let mut groups = std::mem::take(&mut info.section_master_page_files);
        groups.resize(listed.len(), Vec::new());
        let found: Vec<Option<String>> = listed.iter().map(|href| self.resolve(href)).collect();
        let loaded = declared.map_or(listed.len(), |count| count.min(listed.len()));

        let used: HashSet<&str> = found.iter().flatten().map(String::as_str).collect();
        let used_numbers: HashSet<u32> = used.iter().filter_map(|n| section_number(n)).collect();
        // 목록에 없는 본문 파일. 같은 번호가 둘이면 어느 쪽인지 알 수 없다.
        let mut unlisted: BTreeMap<u32, Option<&str>> = BTreeMap::new();
        for name in self
            .exact
            .iter()
            .filter(|name| !used.contains(name.as_str()))
        {
            if let Some(number) = section_number(name).filter(|n| !used_numbers.contains(n)) {
                unlisted
                    .entry(number)
                    .and_modify(|found| *found = None)
                    .or_insert(Some(name));
            }
        }
        let expected = declared.unwrap_or(if listed.is_empty() {
            unlisted.keys().next_back().map_or(0, |&n| n as usize + 1)
        } else {
            listed.len()
        });

        let mut files = Vec::new();
        let mut missing = Vec::new();
        let mut spare_groups = Vec::new();
        for ((href, entry), group) in listed.iter().zip(&found).zip(groups).take(loaded) {
            match entry {
                Some(name) => files.push((name.as_str(), group)),
                None => {
                    missing.push(href.clone());
                    spare_groups.push(group);
                }
            }
        }
        if !missing.is_empty() || (listed.len() < expected && !unlisted.is_empty()) {
            let mut spare_groups = spare_groups.into_iter();
            for name in unlisted.values().flatten() {
                files.push((name, spare_groups.next().unwrap_or_default()));
            }
            if unlisted.values().any(Option::is_some) {
                files.sort_by_key(|(name, _)| section_number(name).unwrap_or(u32::MAX));
            }
            if files.len() >= expected {
                missing.clear();
            }
            let part = |number: u32| format!("Contents/section{number}.xml");
            for (&number, name) in &unlisted {
                if name.is_none() && !missing.contains(&part(number)) {
                    missing.push(part(number));
                }
            }
            // 목록도 없이 개수만 모자라면 비어 있는 번호로 알린다. `secCnt`는 믿을 수 없어 100개까지만 적는다.
            let lost = expected.saturating_sub(files.len()).min(100);
            let empty = (0..).filter(|n| !unlisted.contains_key(n) && !used_numbers.contains(n));
            for number in empty.take(lost) {
                if missing.len() >= lost {
                    break;
                }
                if !missing.contains(&part(number)) {
                    missing.push(part(number));
                }
            }
        }
        (info.section_files, info.section_master_page_files) = files
            .into_iter()
            .map(|(name, group)| (name.to_owned(), group))
            .unzip();
        missing
    }
}
