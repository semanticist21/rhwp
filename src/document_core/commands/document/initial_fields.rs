//! 미기입 누름틀의 원본 안내문을 편집 IR의 빈 값으로 정규화한다.
//! 수정됨(bit15) 필드와 안내문이 아닌 실제 값은 보존한다.
use crate::model::control::{Control, FieldType};
use crate::model::document::Document;
use crate::model::identity::walk::{walk, Node};
use crate::model::paragraph::Paragraph;

pub(super) fn clear(document: &mut Document) {
    for section in &mut document.sections {
        // 본문·중첩 셀·도형 글상자 등 소유 문단을 같은 규칙으로 방문한다.
        walk(&mut section.paragraphs, |node| {
            if let Node::Paragraph(para) = node {
                process_para(para);
            }
            Ok(())
        })
        .expect("문단 정규화 방문자는 오류를 반환하지 않는다");
    }
}

fn process_para(para: &mut Paragraph) {
    // 삭제 대상 field_range 인덱스와 삭제할 문자 범위 수집
    let mut removals: Vec<(usize, usize, usize)> = Vec::new(); // (fr_idx, start, end)
    for (fri, fr) in para.field_ranges.iter().enumerate() {
        if fr.start_char_idx >= fr.end_char_idx {
            continue;
        }
        if let Some(Control::Field(f)) = para.controls.get(fr.control_idx) {
            if f.field_type != FieldType::ClickHere {
                continue;
            }
            if f.properties & (1 << 15) != 0 {
                continue;
            } // 이미 수정된 상태
              // 필드 값이 안내문과 동일한지 확인
              // 빈 안내문도 명시된 Direction일 때만 인정한다. 누락된 안내문은 입력값을 지우지 않는다.
            let guide = f.guide_text().or_else(|| {
                let command = f.command.strip_prefix("Clickhere:set:")?;
                let (length, params) = command.split_once(':')?;
                length.parse::<usize>().ok()?;
                params
                    .strip_prefix("Direction:wstring:0: HelpState:")
                    .map(|_| "")
            });
            if let Some(guide) = guide {
                let chars: Vec<char> = para.text.chars().collect();
                if fr.end_char_idx <= chars.len() {
                    let field_val: String =
                        chars[fr.start_char_idx..fr.end_char_idx].iter().collect();
                    // trailing 공백 제거 후 비교 (한컴이 안내문 뒤에 공백을 추가하는 경우)
                    if field_val.trim_end() == guide || field_val == guide {
                        removals.push((fri, fr.start_char_idx, fr.end_char_idx));
                    }
                }
            }
        }
    }
    // [Task #1893] 삭제 수술의 IR 불변성 완성용 스냅샷 — 삭제 전 char_offsets 는
    // 원본 문자 인덱스→utf16 위치 매핑의 유일한 근거다. removal 좌표는 전부
    // 수집-시점(원본) 인덱스이므로, 원본 스냅샷으로 utf16 범위를 구해
    // 글자 모양과 필드 끝까지 함께 옮겨야 직렬화→재파스가 고정점이 된다.
    let orig_offsets: Vec<u32> = para.char_offsets.clone();
    let orig_chars: Vec<char> = para.text.chars().collect();
    if orig_offsets.len() != orig_chars.len() {
        return;
    }
    // 뒤에서부터 삭제 (인덱스 안정성 유지)
    for &(fri, start, end) in removals.iter().rev() {
        let chars: Vec<char> = para.text.chars().collect();
        // [Task #1620] 다중 removal 처리 중 앞선 removal 이 para.text 를 축소하면(특히
        // 같은 범위를 가리키는 중첩 field_range) 이후 removal 의 수집-시점 (start,end) 가
        // 현재 길이를 초과해 슬라이스 패닉(36396650). 현재 길이 기준 범위를 재검증해 skip.
        if start > end || end > chars.len() {
            continue;
        }
        let new_text: String = chars[..start].iter().chain(chars[end..].iter()).collect();
        para.delete_nb_space_origin_range(start, end);
        para.text = new_text;
        // [Task #1893] char_offsets/char_shapes/char_count 직접 수술 — 원본 utf16
        // 좌표 기준. 역순 처리라 오른쪽 removal 의 시프트가 왼쪽 utf16 좌표에 영향
        // 없고, 삭제 폭(u_end−u_start)은 원본 스냅샷 불변량이다. 컨트롤/필드 마커의
        // 8유닛 갭 구조는 기존 오프셋에 이미 올바르게 인코딩되어 있으므로 감산만으로
        // 보존된다.
        if start < end && end <= orig_offsets.len() {
            let u_start = orig_offsets[start];
            // [#3545] 지워진 본문 run 을 HWPX 저장에서 되살리기 위한 잔재 기록.
            // 한컴 정준형은 미기입 누름틀의 안내문을 파일에 본문 run 으로 남기므로
            // (form-01.hwpx), 기록 없이 저장하면 파일에서 영구 소실된다. 서식까지
            // 되살리도록 그 텍스트를 담던 run 의 char shape 도 함께 남긴다 — 아래
            // 수술이 zero-width 로 접기 전의 원본 좌표에서 조회해야 정확하다.
            let residue_shape_id = para
                .char_shapes
                .iter()
                .rev()
                .find(|cs| cs.start_pos <= u_start)
                .map(|cs| cs.char_shape_id)
                .unwrap_or(0);
            let residue_text: String = orig_chars[start..end].iter().collect();
            let ctrl_idx = para.field_ranges[fri].control_idx;
            if let Some(Control::Field(f)) = para.controls.get_mut(ctrl_idx) {
                f.guide_residue = Some(crate::model::control::GuideResidue {
                    text: residue_text,
                    char_shape_id: residue_shape_id,
                });
            }
            // 뒤 글자부터 글자 폭만큼만 당긴다. 사이에 끼거나 뒤에 붙은 표지의 8유닛은 그대로 남는다.
            para.char_offsets.drain(start..end);
            for i in (start..end).rev() {
                let (from, width) = (orig_offsets[i], Paragraph::char_stream_len(orig_chars[i]));
                let pull = |pos: &mut u32| {
                    if *pos > from {
                        *pos = pos.saturating_sub(width).max(from);
                    }
                };
                para.each_stream_pos(pull);
                // 삭제 범위 안의 경계는 zero-width run 으로 남는다(한컴도 필드값을 지우면
                // 자식 없는 <hp:run/> 을 남긴다).
                (para.char_shapes.iter_mut()).for_each(|shape| pull(&mut shape.start_pos));
                if let Some(tracking) = &mut para.tracking {
                    tracking.delete(from, from + width);
                }
                para.char_count = para.char_count.saturating_sub(width);
            }
        }
    }
    para.settle_marks();
}
