//! 관계형: 머리말·꼬리말 범위 바꾸기(`replaceRangeInHeaderFooter`)는 본문·칸 논리 지우기와 같은 경계로
//! 떠 있는 개체를 남기거나 지우고, HWP·HWPX 저장 뒤에도 같다.
//! 주석 갱신 2026-12-16T15:00:00+09:00. 새 파일.
//! 입력은 메모리에서 공개 편집 API로 만든 머리말 문단이며 독립 Print의 실물 px 좌표나 golden을 고정하지 않는다.
//! 시각 raw 측정은 이 합성 편집 API 검사에 비해당이다.
//!
//! 기준(한/글 규칙): 글이 있는 문단의 논리 끝에서 시작한 범위는 그 끝 개체를 남기고, 거기서 끝난 범위는
//! 담는다. 개체만 든 빈 문단의 0은 개체 앞이라, 그 앞 문단 나누기만 지우면 개체가 남고 그 문단부터 고르면
//! 함께 지운다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use serde_json::Value;

fn ok(text: &str) -> Value {
    let value: Value = serde_json::from_str(text).unwrap();
    assert_eq!(value["ok"], true, "{value}");
    value
}

/// 머리말 문단을 `texts`대로 만들고 `(문단, 글자 자리)`마다 앞에 떠 있는 사각형을 둔다.
fn header(texts: &[&str], shapes: &[(usize, usize)]) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let owner = ok(&core.create_header_footer_native(0, true, 0).unwrap());
    let host = owner["paraIndex"].as_u64().unwrap() as usize;
    let hf = owner["controlIndex"].as_u64().unwrap() as usize;
    for (index, text) in texts.iter().enumerate() {
        if index > 0 {
            let previous = texts[index - 1].chars().count();
            ok(&core
                .split_paragraph_in_header_footer_native(0, true, 0, index - 1, previous, None)
                .unwrap());
        }
        if !text.is_empty() {
            ok(&core
                .insert_text_in_header_footer_native(0, true, 0, index, 0, text)
                .unwrap());
        }
    }
    for &(para, offset) in shapes {
        ok(&core
            .create_shape_control_by_path_native(
                0,
                host,
                &[(hf, 0, para)],
                offset,
                (3000, 2000),
                (10000, 0),
                false,
                "InFrontOfText",
                "rectangle",
                (false, false),
                &[],
                None,
            )
            .unwrap());
    }
    core
}

/// 머리말 문단마다 글 사이에 개체를 놓인 글자 자리와 저장 차례대로 끼워 읽는다.
fn snapshot(core: &DocumentCore) -> Vec<String> {
    let paragraphs: &[Paragraph] = core.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .find_map(|control| match control {
            Control::Header(h) => Some(h.paragraphs.as_slice()),
            _ => None,
        })
        .unwrap();
    paragraphs
        .iter()
        .map(|para| {
            let positions = para.control_text_positions();
            let chars: Vec<char> = para.text.chars().collect();
            let mut out = String::new();
            for at in 0..=chars.len() {
                for (control, &position) in para.controls.iter().zip(&positions) {
                    if position == at {
                        out.push_str(match control {
                            Control::Shape(_) => "[도형~]",
                            _ => "[기타]",
                        });
                    }
                }
                out.extend(chars.get(at));
            }
            out
        })
        .collect()
}

fn check(
    texts: &[&str],
    shapes: &[(usize, usize)],
    (start, end): ((usize, usize), (usize, usize)),
    replacement: &str,
    expected: &[&str],
) {
    let mut core = header(texts, shapes);
    let label = format!("{texts:?} {start:?}-{end:?} {replacement:?}");
    ok(&core
        .replace_range_in_header_footer_native(
            0,
            true,
            0,
            start.0,
            start.1,
            end.0,
            end.1,
            replacement,
        )
        .unwrap());
    assert_eq!(snapshot(&core), expected, "{label} 지운 직후");
    for (format, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(snapshot(&reopened), expected, "{label} {format} 다시 열기");
    }
}

#[test]
fn header_footer_range_follows_the_body_boundary_rule() {
    // 문단 논리 끝에서 시작한 범위는 그 끝 개체를 남긴다.
    check(
        &["가나다", "라마"],
        &[(0, 3)],
        ((0, 3), (1, 1)),
        "",
        &["가나다[도형~]마"],
    );
    // 논리 끝에서 끝난 범위는 문단 끝 개체를 담는다.
    check(&["가나다"], &[(0, 3)], ((0, 1), (0, 3)), "", &["가"]);
    // 개체만 든 빈 문단 앞 문단 나누기만 지우면 개체가 남는다.
    check(
        &["가나", "", "다"],
        &[(1, 0)],
        ((0, 2), (1, 0)),
        "",
        &["가나[도형~]", "다"],
    );
    // 그 빈 문단 0부터 고르면 개체도 지운다.
    check(
        &["가나", "", "다"],
        &[(1, 0)],
        ((1, 0), (2, 0)),
        "",
        &["가나", "다"],
    );
    // 바꿀 글의 줄바꿈은 새 문단이 되고 선택 뒤 글은 마지막 줄에 붙는다.
    check(
        &["가나다라"],
        &[],
        ((0, 1), (0, 3)),
        "X\nY",
        &["가X", "Y라"],
    );
}
