//! HWPX의 표시·출력 설정 가운데 편집 엔진이 직접 계산하지 않는 선택 속성.

/// 소유 개체와 함께 복사하는 속성 트리. 요소 이름은 지원하는 스키마에서만 선택한다.
/// 수치의 표기, 빈 속성과 자식 순서를 보존하고 XML 이스케이프는 출력할 때 한 번 적용한다.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct HwpxProperty {
    pub(crate) tag: &'static str,
    pub(crate) attributes: Vec<(String, String)>,
    pub(crate) value: String,
    pub(crate) children: Vec<HwpxProperty>,
}

impl HwpxProperty {
    /// 개체 하이퍼링크 매개변수(539 → 623 → 613)의 주소.
    pub(crate) fn hyperlink(&self) -> Option<&str> {
        let named = |prop: &HwpxProperty, id: &str| {
            (prop.attributes.iter()).any(|(key, value)| key == "name" && value == id)
        };
        named(self, "539").then_some(())?;
        (self.children.iter())
            .filter(|list| list.tag == "hp:listParam" && named(list, "623"))
            .flat_map(|list| &list.children)
            .find(|item| {
                item.tag == "hp:stringParam" && named(item, "613") && !item.value.is_empty()
            })
            .map(|item| item.value.as_str())
    }

    /// `href`만으로 똑같이 다시 쓸 수 있는 하이퍼링크 매개변수인지.
    pub(crate) fn is_plain_hyperlink(&self) -> bool {
        fn only<'a>(prop: &'a HwpxProperty, attributes: &[(&str, &str)]) -> bool {
            prop.attributes
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .eq(attributes.iter().copied())
        }
        self.hyperlink().is_some()
            && only(self, &[("cnt", "1"), ("name", "539")])
            && matches!(self.children.as_slice(), [list]
                if only(list, &[("cnt", "1"), ("name", "623")])
                    && matches!(list.children.as_slice(), [item] if only(item, &[("name", "613")])))
    }
}
