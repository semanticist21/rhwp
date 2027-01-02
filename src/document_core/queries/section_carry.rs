//! 구역의 쪽을 마무리한다: 앞 구역에서 이어받는 쪽 번호·쪽 번호 위치·머리말·꼬리말·바탕쪽과, 쪽 번호의 홀짝이 정하는
//! 맞쪽 여백.
//!
//! 구역 안의 쪽 나누기는 앞 구역을 보지 않는다. 그래서 앞 구역의 쪽 수나 머리말이 바뀌면 뒤 구역은 쪽을 다시 나누지
//! 않고 마무리만 다시 한다.

use super::rendering::{apply_page_number_layouts_for_section, assign_master_pages_for_section};
use crate::model::control::{AutoNumberType, Control};
use crate::model::document::Section;
use crate::model::header_footer::HeaderFooterApply;
use crate::renderer::page_number::{PageControlEvents, PageNumberAssigner};
use crate::renderer::pagination::{
    collect_header_footer_controls_with_storage, header_footer_carried_hosts_with_storage,
    ActiveHeaderFooter, HeaderFooterRef, MasterPageRef, PaginationResult, SectionCarry,
};
use crate::storage::{try_clone, CloneWithStorage, Storage};

impl SectionCarry {
    /// 마무리한 구역 `index`의 상태를 다음 구역에 넘긴다.
    ///
    /// 구역에서 사용하지 않은 홀짝 슬롯도 정의 순서대로 넘긴다. 쪽의 활성 참조만 읽으면 홀수 한 쪽 구역의 Even 정의가
    /// 사라진다.
    pub(super) fn pass<S: Storage>(
        &mut self,
        index: usize,
        section: &Section,
        result: &PaginationResult,
        storage: &S,
    ) -> Result<(), S::Error> {
        if let Some(last) = result.pages.last() {
            if last.page_number_pos.is_some() {
                self.page_number_pos = try_clone(&last.page_number_pos, storage)?;
            }
            self.last_page_number = last.page_number;
        }
        let (entries, _) =
            collect_header_footer_controls_with_storage(&section.paragraphs, index, storage)?;
        for (_, reference, is_header, apply_to) in entries {
            let (odd, even) = if is_header {
                (&mut self.header_odd, &mut self.header_even)
            } else {
                (&mut self.footer_odd, &mut self.footer_even)
            };
            hand_over(apply_to, reference, odd, even, storage)?;
        }
        let masters = section.section_def.master_pages.iter().enumerate();
        for (master_page_index, master) in masters.filter(|(_, master)| !master.is_extension) {
            let reference = MasterPageRef {
                section_index: index,
                master_page_index,
            };
            hand_over(
                master.apply_to,
                reference,
                &mut self.master_odd,
                &mut self.master_even,
                storage,
            )?;
        }
        Ok(())
    }
}

fn hand_over<T: CloneWithStorage, S: Storage>(
    apply_to: HeaderFooterApply,
    reference: T,
    odd: &mut Option<T>,
    even: &mut Option<T>,
    storage: &S,
) -> Result<(), S::Error> {
    if apply_to != HeaderFooterApply::Even {
        *odd = Some(try_clone(&reference, storage)?);
    }
    if apply_to != HeaderFooterApply::Odd {
        *even = Some(reference);
    }
    Ok(())
}

/// 구역 안에서 1부터 매긴 쪽 번호에 더할 값.
///
/// 구역 정의의 시작 번호(한/글 [구역 설정]-[시작 쪽 번호]-사용자, `page_num > 0`)가 있으면 구역 첫 쪽을 그 번호로
/// 매긴다. 없으면 NewNumber(Page) 컨트롤이 없을 때 이전 구역에서 이어진다.
fn page_number_offset(section: &Section, carried: u32) -> u32 {
    let definition = &section.section_def;
    if definition.page_num > 0 {
        return u32::from(definition.page_num) - 1;
    }
    let restarts = section
        .paragraphs
        .iter()
        .flat_map(|p| &p.controls)
        .any(|c| matches!(c, Control::NewNumber(n) if n.number_type == AutoNumberType::Page));
    if restarts {
        return 0;
    }
    // 시작 쪽 번호 홀수(1)·짝수(2): 한컴 12.30은 빈 쪽을 넣지 않고, 이어 받을 번호가 그 홀짝이 아니면 번호를 하나
    // 건너뛴다(첫 구역은 1에서 2로).
    let starts_odd = (carried + 1) % 2 == 1;
    match definition.page_num_type {
        1 if !starts_odd => carried + 1,
        2 if starts_odd => carried + 1,
        _ => carried,
    }
}

/// 나눈 쪽에 `carry`를 이어 마무리한다. 이미 마무리한 구역에 다시 불러도 된다. 다만 이어받는 쪽 번호 위치가 달라졌으면
/// 쪽을 다시 나눈 결과로 불러야 한다. 이어받은 위치와 제 위치가 쪽에서 구별되지 않는다.
pub(super) fn finish_section_pages<S: Storage>(
    result: &mut PaginationResult,
    index: usize,
    section: &Section,
    carry: &SectionCarry,
    storage: &S,
) -> Result<(), S::Error> {
    // 새 구역의 첫 위치 선언이 실제로 적용되기 전까지는 앞 구역 설정을 잇는다. 구역 뒤쪽에 선언이 있다는 이유로 그 앞
    // 쪽들의 쪽번호를 지우지 않는다. 명시적인 위치 0도 Some이므로, 첫 선언 이후의 표시/감추기는 그대로 보존한다.
    if carry.page_number_pos.is_some() {
        for page in (result.pages.iter_mut()).take_while(|page| page.page_number_pos.is_none()) {
            page.page_number_pos = try_clone(&carry.page_number_pos, storage)?;
        }
    }

    // [Issue #6206] 표 셀 안 `newNum`은 `page_number_offset`의 최상위 스캔에 걸리지 않는다. 그런 구역에도 이어 받은
    // 번호를 더하되, 재시작이 발화한 쪽부터는 멈춘다. `새 번호로 시작` 값은 절대값이라 더하면 안 된다.
    let offset = page_number_offset(section, carry.last_page_number);
    // 홀짝 조정(`pgct`)은 이어 받은 번호로 다시 센다. 구역 안 번호로 고른 홀짝에 번호를 더하면 어긋난다.
    if std::mem::replace(&mut result.page_number_offset, offset) != offset {
        let events =
            PageControlEvents::collect_with_storage(&result.pages, &section.paragraphs, storage)?;
        let mut numbers = PageNumberAssigner::new_for_pages(&events.new_numbers, offset + 1)
            .with_parity_adjusts(&events.parity_adjusts);
        for page in (result.pages.iter_mut()).take_while(|page| !page.page_number_restarted) {
            page.page_number = numbers.assign_with_storage(page, storage)?;
        }
    }
    // 맞쪽 여백, 바탕쪽, 머리말·꼬리말은 모두 최종 쪽 번호로 고른다.
    apply_page_number_layouts_for_section(result, section);
    assign_master_pages_for_section(
        result,
        index,
        section,
        &carry.master_odd,
        &carry.master_even,
    );

    // 규칙은 pagination과 같은 `ActiveHeaderFooter`를 쓴다. 같은 규칙의 사본을 여기에 따로 두면 홀짝만 보고 구체성을
    // 놓친다 (#3234).
    let (entries, _) =
        collect_header_footer_controls_with_storage(&section.paragraphs, index, storage)?;
    let hosts =
        header_footer_carried_hosts_with_storage(&result.pages, &section.paragraphs, storage)?;
    let mut active = ActiveHeaderFooter::default();
    for (page, host) in result.pages.iter_mut().zip(hosts) {
        // 머리말은 정의된 문단이 나온 쪽부터 적용된다.
        if let Some(last) = page.header_footer_last_paragraph(host) {
            active.accumulate_with_storage(&entries, last, storage)?;
        }
        let (header, footer) = active.active_with_storage(page.page_number, storage)?;
        // [#5802] 이 구역에 그 홀짝의 정의가 아직 없으면 앞 구역의 같은 홀짝 정의를 잇는다. 홀짝을 바꿔 잇지는 않는다.
        // 홀수 전용 정의가 짝수 쪽에 번지지 않게.
        let (carried_header, carried_footer): (&Option<HeaderFooterRef>, _) =
            if page.page_number % 2 == 1 {
                (&carry.header_odd, &carry.footer_odd)
            } else {
                (&carry.header_even, &carry.footer_even)
            };
        page.active_header = match header {
            None => try_clone(carried_header, storage)?,
            own => own,
        };
        page.active_footer = match footer {
            None => try_clone(carried_footer, storage)?,
            own => own,
        };
    }
    // 첫 쪽 감추기
    if let Some(first) = result.pages.first_mut() {
        if section.section_def.hide_header {
            first.active_header = None;
        }
        if section.section_def.hide_footer {
            first.active_footer = None;
        }
    }
    result.carried = try_clone(carry, storage)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::document_core::DocumentCore;

    type Edit = fn(&mut DocumentCore);

    /// 구역마다 한 문단씩 쪽을 나눈 문서. `pages`는 구역의 쪽 수다.
    fn document(pages: &[usize]) -> DocumentCore {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        for section in 1..pages.len() {
            core.insert_text_native(section - 1, 0, 0, "글").unwrap();
            core.split_section_native(section - 1, 0, 1).unwrap();
        }
        core.insert_text_native(pages.len() - 1, 0, 0, "글")
            .unwrap();
        for (section, &count) in pages.iter().enumerate() {
            for _ in 1..count {
                add_page(&mut core, section);
            }
        }
        core
    }

    fn add_page(core: &mut DocumentCore, section: usize) {
        let last = core.document.sections[section].paragraphs.len() - 1;
        let end = core.document.sections[section].paragraphs[last]
            .text
            .chars()
            .count();
        core.insert_page_break_native(section, last, end).unwrap();
        core.insert_text_native(section, last + 1, 0, "쪽").unwrap();
    }

    fn remove_page(core: &mut DocumentCore, section: usize) {
        let last = core.document.sections[section].paragraphs.len() - 1;
        core.delete_range_native(section, last - 1, 1, last, 1, None)
            .unwrap();
    }

    fn numbers(core: &DocumentCore) -> Vec<Vec<u32>> {
        (core.pagination.iter())
            .map(|section| section.pages.iter().map(|page| page.page_number).collect())
            .collect()
    }

    /// 쪽마다 쪽 번호에 달린 것과 그린 모양.
    fn pages(core: &DocumentCore) -> Vec<String> {
        let all = core.pagination.iter().flat_map(|section| &section.pages);
        all.enumerate()
            .map(|(index, page)| {
                let tree = core.build_page_render_tree(index as u32).unwrap();
                format!(
                    "{} {:?} {:?} {:?} {:?} {:?} {:?}\n{}",
                    page.page_number,
                    page.active_header,
                    page.active_footer,
                    page.active_master_page,
                    page.page_number_pos,
                    page.page_hide.is_some(),
                    page.layout.body_area,
                    serde_json::to_string(&tree.root).unwrap()
                )
            })
            .collect()
    }

    /// 편집할 때마다 모든 구역을 새로 나눈 것과 같아야 한다.
    fn same_as_full_layout(core: &mut DocumentCore, case: &str) {
        let (live, live_numbers) = (pages(core), numbers(core));
        core.mark_all_sections_dirty();
        core.paginate();
        assert_eq!(live_numbers, numbers(core), "{case}");
        for (index, (live, full)) in live.iter().zip(pages(core)).enumerate() {
            assert_eq!(*live, full, "{case} {index}쪽");
        }
    }

    #[test]
    fn later_sections_follow_the_pages_of_earlier_ones() {
        let mut core = document(&[1, 2, 2]);
        assert_eq!(numbers(&core), [vec![1], vec![2, 3], vec![4, 5]]);
        add_page(&mut core, 0);
        assert_eq!(numbers(&core), [vec![1, 2], vec![3, 4], vec![5, 6]]);
        add_page(&mut core, 0);
        assert_eq!(numbers(&core), [vec![1, 2, 3], vec![4, 5], vec![6, 7]]);
        let undo = core.save_snapshot_native();
        remove_page(&mut core, 0);
        remove_page(&mut core, 1);
        assert_eq!(numbers(&core), [vec![1, 2], vec![3], vec![4, 5]]);
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            assert_eq!(
                numbers(&DocumentCore::from_bytes(&bytes).unwrap()),
                numbers(&core)
            );
        }
        core.restore_snapshot_native(undo).unwrap();
        assert_eq!(numbers(&core), [vec![1, 2, 3], vec![4, 5], vec![6, 7]]);
    }

    /// 여러 곳을 한 번에 바꾸어 마지막에 쪽을 나눠도 같다.
    #[test]
    fn a_batch_renumbers_later_sections_once() {
        let mut core = document(&[1, 2]);
        core.begin_batch_native().unwrap();
        add_page(&mut core, 0);
        add_page(&mut core, 0);
        core.end_batch_native().unwrap();
        assert_eq!(numbers(&core), [vec![1, 2, 3], vec![4, 5]]);
    }

    #[test]
    fn a_later_section_that_starts_its_own_numbers_keeps_them() {
        let mut core = document(&[1, 2, 2]);
        core.document.sections[1].section_def.page_num = 5;
        core.mark_all_sections_dirty();
        core.paginate();
        assert_eq!(numbers(&core), [vec![1], vec![5, 6], vec![7, 8]]);
        add_page(&mut core, 0);
        assert_eq!(numbers(&core), [vec![1, 2], vec![5, 6], vec![7, 8]]);

        let mut core = document(&[1, 3, 1]);
        core.insert_new_number_native(1, 1, 0, 20).unwrap();
        let restarted = numbers(&core)[1..].to_vec();
        add_page(&mut core, 0);
        assert_eq!(numbers(&core)[1..], restarted);
        same_as_full_layout(&mut core, "새 번호");
    }

    /// 쪽 중간의 홀짝 조정은 구역 안 차례가 아니라 이어 받은 번호를 본다.
    #[test]
    fn an_odd_or_even_start_inside_a_later_section_counts_from_the_earlier_ones() {
        use crate::model::control::{Control, PageNumCtrl, PageStartsOn};
        let mut core = document(&[1, 3, 1]);
        let page_starts_on = PageStartsOn::Odd;
        let start = Control::PageNumCtrl(PageNumCtrl { page_starts_on });
        core.document.sections[1].paragraphs[1].controls.push(start);
        core.mark_all_sections_dirty();
        core.paginate();
        assert_eq!(numbers(&core), [vec![1], vec![2, 3, 4], vec![5]]);
        add_page(&mut core, 0);
        assert_eq!(numbers(&core), [vec![1, 2], vec![3, 5, 6], vec![7]]);
        same_as_full_layout(&mut core, "홀수 쪽부터");
        remove_page(&mut core, 0);
        assert_eq!(numbers(&core), [vec![1], vec![2, 3, 4], vec![5]]);
    }

    #[test]
    fn everything_chosen_by_the_page_number_follows_it() {
        let setups: [(&str, Edit); 9] = [
            ("홀짝 머리말", |core| {
                for (apply, text) in [(1, "짝수"), (2, "홀수")] {
                    core.create_header_footer_native(0, true, apply).unwrap();
                    core.insert_text_in_header_footer_native(0, true, apply, 0, 0, text)
                        .unwrap();
                }
            }),
            ("뒤 구역의 홀수 꼬리말", |core| {
                for (section, apply, text) in [(0, 0, "양쪽"), (1, 2, "홀수")] {
                    core.create_header_footer_native(section, false, apply)
                        .unwrap();
                    core.insert_text_in_header_footer_native(section, false, apply, 0, 0, text)
                        .unwrap();
                }
            }),
            ("머리말의 쪽 번호", |core| {
                core.create_header_footer_native(0, true, 0).unwrap();
                core.insert_page_number_in_hf_native(0, true, 0, 0, 0, 0)
                    .unwrap();
            }),
            ("로마자 쪽 번호", |core| {
                core.set_page_number_position_native(0, 5, 2, true).unwrap();
            }),
            ("감춘 쪽", |core| {
                core.set_page_number_position_native(0, 5, 0, false)
                    .unwrap();
                core.set_page_hide_native(1, 0, true, true, true, false, false, true)
                    .unwrap();
            }),
            ("홀짝 바탕쪽", |core| {
                for apply in [1, 2] {
                    core.create_master_page_native(0, &format!(r#"{{"applyTo":{apply}}}"#))
                        .unwrap();
                }
            }),
            ("맞쪽 여백", |core| {
                for section in &mut core.document.sections {
                    let page = &mut section.section_def.page_def;
                    page.binding = crate::model::page::BindingMethod::DuplexSided;
                    page.margin_left += 3000;
                }
            }),
            ("홀수 쪽에서 시작", |core| {
                core.document.sections[1].section_def.page_num_type = 1;
            }),
            ("본문의 쪽 번호", |core| {
                core.insert_auto_number_at(1, 1, 0, crate::model::control::AutoNumberType::Page)
                    .unwrap();
            }),
        ];
        let edits: [(&str, Edit); 5] = [
            ("늘리기", |core| add_page(core, 0)),
            ("또 늘리기", |core| add_page(core, 0)),
            ("가운데 구역 늘리기", |core| add_page(core, 1)),
            ("줄이기", |core| remove_page(core, 0)),
            ("첫 문단 앞에 문단 넣기", |core| {
                core.split_paragraph_native(0, 0, 0, None).unwrap();
            }),
        ];
        for (name, setup) in setups {
            for count in 1..=edits.len() {
                let mut core = document(&[1, 3, 2]);
                setup(&mut core);
                core.mark_all_sections_dirty();
                core.paginate();
                for (_, edit) in &edits[..count] {
                    edit(&mut core);
                }
                same_as_full_layout(&mut core, &format!("{name} {}", edits[count - 1].0));
            }
        }
    }

    /// 앞 구역의 머리말과 쪽 번호 위치를 바꾸면 이어받는 구역도 바뀐다.
    #[test]
    fn later_sections_follow_the_header_and_number_place_of_earlier_ones() {
        let mut core = document(&[1, 2, 1]);
        core.create_header_footer_native(0, true, 0).unwrap();
        same_as_full_layout(&mut core, "머리말 넣기");
        core.set_page_number_position_native(0, 5, 0, false)
            .unwrap();
        same_as_full_layout(&mut core, "쪽 번호 넣기");
        core.set_page_number_position_native(0, 2, 2, false)
            .unwrap();
        same_as_full_layout(&mut core, "쪽 번호 옮기기");
    }

    /// 쪽 수가 그대로인 입력은 뒤 구역을 건드리지 않고, 쪽 수가 바뀌어도 뒤 구역의 쪽을 다시 나누지 않는다.
    #[test]
    fn later_sections_are_not_laid_out_again() {
        let mut core = document(&[1, 3]);
        // 쪽을 다시 나누면 사라지는 표시
        core.pagination[1].hidden_empty_paras.insert(usize::MAX);
        core.insert_text_native(0, 0, 0, "가").unwrap();
        add_page(&mut core, 0);
        assert_eq!(numbers(&core), [vec![1, 2], vec![3, 4, 5]]);
        assert!(core.pagination[1].hidden_empty_paras.contains(&usize::MAX));
    }
}
