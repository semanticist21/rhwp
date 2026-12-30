//! content.hpf가 적은 경로와 ZIP에 실제로 든 엔트리를 맞춘다.
//!
//! 다른 프로그램이 만들거나 다시 묶은 HWPX는 목록의 경로와 엔트리 이름이 어긋난다. 본문이 파일 안에 있으면
//! 찾아 열고, 정말 없으면 어느 파일이 없는지 돌려준다. 경로는 믿을 수 없는 입력이라 ZIP 안의 이름과
//! 견주기만 하고, 두 엔트리가 똑같이 맞으면 어느 쪽도 고르지 않는다.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::content::{PackageInfo, PackageItem};
use super::is_internal_ole_package_item;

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

/// 견줄 때 쓰는 경로. 퍼센트 인코딩을 풀고, 맥이 푼 한글 이름(NFD)과 맞도록 한글을 자모로 푼다.
fn key(path: &str) -> String {
    let mut out = String::new();
    for letter in normal(&percent_decoded(path)).chars() {
        let Some(at) = (letter as u32).checked_sub(0xAC00).filter(|&at| at < 11172) else {
            out.push(letter);
            continue;
        };
        let tail = at % 28;
        let jamo = [0x1100 + at / 588, 0x1161 + at % 588 / 28, 0x11A7 + tail];
        let count = if tail == 0 { 2 } else { 3 };
        out.extend(jamo[..count].iter().copied().filter_map(char::from_u32));
    }
    out
}

/// 이름만으로 찾아 볼 폴더. 백업·미리보기 폴더의 같은 이름은 그 파일이 아니다.
const FILE_FOLDERS: [&str; 3] = ["", "contents", "bindata"];

/// 이름을 아는 만큼만 적는 빠진 파일 수. `secCnt`와 번호는 믿을 수 없는 값이다.
const MOST_MISSING: usize = 100;

/// ZIP에 든 엔트리의 이름표. 표기만 다른 이름이 둘 이상이면 `None`을 담아 고르지 않는다.
pub(super) struct Entries {
    exact: HashSet<String>,
    by_path: HashMap<String, Option<String>>,
    by_file: HashMap<String, Option<String>>,
    /// `BinData/` 파일의 확장자를 뺀 이름.
    by_stem: HashMap<String, Option<String>>,
}

impl Entries {
    pub(super) fn new(names: Vec<String>) -> Self {
        let mut by_path = HashMap::new();
        let mut by_file = HashMap::new();
        let mut by_stem = HashMap::new();
        let mut add = |map: &mut HashMap<String, Option<String>>, key: &str, name: &String| {
            map.entry(key.to_owned())
                .and_modify(|found| *found = None)
                .or_insert_with(|| Some(name.clone()));
        };
        for name in names.iter().filter(|name| !name.is_empty()) {
            let path = key(name);
            let (folder, file) = path.rsplit_once('/').unwrap_or(("", &path));
            if FILE_FOLDERS.contains(&folder) {
                add(&mut by_file, file, name);
            }
            if folder == "bindata" {
                let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
                add(&mut by_stem, stem, name);
            }
            add(&mut by_path, &path, name);
        }
        Self {
            exact: names.into_iter().filter(|name| !name.is_empty()).collect(),
            by_path,
            by_file,
            by_stem,
        }
    }

    /// 경로가 가리키는 엔트리가 하나로 정해지는지. 표기만 다른 엔트리가 둘이면 읽는 쪽도 고르지 못한다.
    pub(super) fn contains(&self, path: &str) -> bool {
        self.exact.contains(path) || matches!(self.by_path.get(&key(path)), Some(Some(_)))
    }

    /// 읽을 수 없는 엔트리를 없는 파일로 다룬다.
    pub(super) fn forget(&mut self, path: &str) {
        self.exact.retain(|name| !same_entry_path(name, path));
        self.by_path.remove(&key(path));
    }

    /// 목록에 없는 그림·개체 참조 `id`와 이름이 같은 `BinData/` 파일.
    pub(super) fn bin_data(&self, id: &str) -> Option<String> {
        self.by_stem.get(&key(id)).cloned().flatten()
    }

    /// 목록의 경로가 가리키는 엔트리 이름. 적힌 그대로, 표기 차이, `Contents/` 기준, 파일 이름 차례로 찾는다.
    pub(super) fn resolve(&self, href: &str) -> Option<String> {
        let href = quick_xml::escape::unescape(href).unwrap_or(href.into());
        if self.exact.contains(href.as_ref()) {
            return Some(href.into_owned());
        }
        let relative = key(&format!("Contents/{href}"));
        for path in [&key(&href), &relative] {
            if let Some(found) = self.by_path.get(path) {
                return found.clone();
            }
        }
        self.by_file
            .get(relative.rsplit('/').next().unwrap_or_default())
            .cloned()
            .flatten()
    }

    /// 목록의 경로마다 엔트리 이름. 다른 파일을 가리키는 두 경로가 한 엔트리에 닿으면 적힌 그대로인 쪽이나
    /// 먼저 적은 쪽만 그 엔트리를 갖는다. 나머지는 없는 파일이다.
    fn resolve_all<'a>(
        &self,
        hrefs: impl Iterator<Item = &'a String>,
    ) -> HashMap<String, Option<String>> {
        let hrefs: Vec<&String> = hrefs.collect();
        let mut owners: HashMap<String, String> = hrefs
            .iter()
            .filter(|href| self.exact.contains(href.as_str()))
            .map(|href| (href.to_string(), key(href)))
            .collect();
        let mut found = HashMap::new();
        for href in hrefs {
            if !found.contains_key(href) {
                let path = key(href);
                let entry = self.resolve(href).filter(|entry| {
                    *owners.entry(entry.clone()).or_insert_with(|| path.clone()) == path
                });
                found.insert(href.clone(), entry);
            }
        }
        found
    }

    /// 구역 말고 목록에 있는 파일의 경로를 실제 엔트리 이름으로 바꾸고, 파일 안에 없는 그림·개체의 이름을
    /// 돌려준다. 없는 파일은 적힌 대로 둔다. 바탕쪽은 구역이 쓸 때 읽으면서 알린다.
    pub(super) fn match_parts(&self, info: &mut PackageInfo) -> Vec<String> {
        // 경로가 빈 그림은 자료가 없는 자리다. 잃은 파일이 아니라 알리지 않는다.
        let embedded = |item: &PackageItem| {
            !item.href.is_empty() && (item.is_embedded || is_internal_ole_package_item(item))
        };
        let listed = (info.bin_data_items.iter().filter(|item| embedded(item)))
            .chain(&info.master_page_items)
            .map(|item| &item.href)
            .chain(info.section_master_page_files.iter().flatten())
            .chain(info.template_parts.iter().map(|(_, href)| href));
        let found = self.resolve_all(listed);
        // 경로만 빈 그림은 이름이 같은 파일이 남아 있고 다른 항목이 그 파일을 쓰지 않을 때만 잇는다.
        let mut used: HashSet<String> = found.values().flatten().cloned().collect();
        for item in &mut info.bin_data_items {
            if item.href.is_empty() {
                if let Some(name) = self.bin_data(&item.id).filter(|name| !used.contains(name)) {
                    used.insert(name.clone());
                    item.href = name;
                    item.is_embedded = true;
                }
            }
        }
        let absent = (info.bin_data_items.iter())
            .filter(|item| embedded(item) && matches!(found.get(&item.href), Some(None)))
            .map(|item| item.href.clone())
            .collect();
        let bin_data = (info.bin_data_items.iter_mut()).filter(|item| embedded(item));
        for href in bin_data
            .chain(&mut info.master_page_items)
            .map(|item| &mut item.href)
            .chain(info.section_master_page_files.iter_mut().flatten())
            .chain(info.template_parts.iter_mut().map(|(_, href)| href))
        {
            if let Some(Some(name)) = found.get(href) {
                *href = name.clone();
            }
        }
        absent
    }

    /// 구역 목록을 실제 엔트리로 바꾸고, 파일 안에 없는 구역의 이름을 돌려준다.
    ///
    /// 한/글은 header.xml `secCnt`(`declared`)만큼 앞 구역만 읽으므로 그 뒤 항목은 버린다. 목록에 있는
    /// 구역이 없거나 목록이 `secCnt`보다 짧으면 목록에 없는 본문 파일을 모자란 만큼만 번호 순서로 연다.
    pub(super) fn match_sections(
        &self,
        info: &mut PackageInfo,
        declared: Option<usize>,
    ) -> Vec<String> {
        let declared = declared.filter(|&count| count >= 1);
        let listed = std::mem::take(&mut info.section_files);
        let mut groups = std::mem::take(&mut info.section_master_page_files);
        groups.resize(listed.len(), Vec::new());
        let resolved = self.resolve_all(listed.iter());
        let found: Vec<Option<String>> = (listed.iter())
            .map(|href| resolved.get(href).cloned().flatten())
            .collect();
        // 표기만 다른 두 경로가 한 엔트리를 가리키면 한 번만 연다. 똑같이 두 번 적은 구역은 적힌 대로 둔다.
        let mut spelled = HashMap::new();
        let ((listed, found), groups): ((Vec<String>, Vec<Option<String>>), Vec<Vec<String>>) =
            (listed.into_iter().zip(found).zip(groups))
                .filter(|((href, entry), _)| match entry {
                    Some(entry) => {
                        spelled.entry(entry.clone()).or_insert_with(|| href.clone()) == href
                    }
                    None => true,
                })
                .unzip();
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
        // 목록도 `secCnt`도 없으면 번호의 빈자리로 센다. 터무니없는 번호면 있는 파일 수만 믿는다.
        let expected = declared.unwrap_or(if listed.is_empty() {
            (unlisted.keys().next_back())
                .map(|&last| last as usize + 1)
                .filter(|&count| count <= MOST_MISSING)
                .unwrap_or(unlisted.len())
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
        let wanted = expected.saturating_sub(files.len());
        if wanted > 0 {
            let mut spare_groups = spare_groups.into_iter();
            let candidates = unlisted.iter().filter_map(|(&n, name)| Some((n, (*name)?)));
            let surplus = candidates.clone().count() > wanted;
            // 적힌 차례를 지키며, 번호가 더 큰 첫 구역 앞에 끼운다.
            let mut added = candidates
                .take(wanted)
                .map(|(number, name)| (number, (name, spare_groups.next().unwrap_or_default())))
                .peekable();
            for file in std::mem::take(&mut files) {
                let number = section_number(file.0);
                while let Some((_, part)) = added.next_if(|(n, _)| number > Some(*n)) {
                    files.push(part);
                }
                files.push(file);
            }
            files.extend(added.map(|(_, part)| part));
            // 남는 본문 파일이 있으면 적힌 구역이 그 가운데 어느 것인지 알 수 없으므로 없다고 알린다.
            if files.len() >= expected && !surplus {
                missing.clear();
            }
        }
        let lost = expected.saturating_sub(files.len()).min(MOST_MISSING);
        if lost > 0 {
            let part = |number: u32| format!("Contents/section{number}.xml");
            let mut named: HashSet<String> = missing.iter().cloned().collect();
            for (&number, name) in &unlisted {
                if name.is_none() && named.insert(part(number)) {
                    missing.push(part(number));
                }
            }
            // 적힌 이름 없이 개수만 모자라면 비어 있는 번호로 알린다.
            let empty = (0..).filter(|n| !unlisted.contains_key(n) && !used_numbers.contains(n));
            for number in empty.take(lost) {
                if missing.len() >= lost {
                    break;
                }
                if named.insert(part(number)) {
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
