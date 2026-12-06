//! 누름틀·코드 필드 슬롯 셈: 숨은 슬롯(새 번호·자동 번호·하이퍼링크)이 있는 문단, 겹친 필드,
//! 문단 맨 앞 빈 누름틀, 다른 조판 부호가 있는 누름틀 문단에서도 넣기·지우기·입력이 제자리를 지킨다.

use rhwp::document_core::hyperlink::HyperlinkTarget;
use rhwp::document_core::DocumentCore;
use rhwp::model::control::{AutoNumberType, Control};
use serde_json::Value;

fn reopen(core: &DocumentCore, hwpx: bool) -> DocumentCore {
    let bytes = if hwpx {
        core.export_hwpx_native()
    } else {
        core.export_hwp_native()
    };
    DocumentCore::from_bytes(&bytes.unwrap()).unwrap()
}

fn build(text: &str, edit: impl FnOnce(&mut DocumentCore)) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, text).unwrap();
    edit(&mut core);
    reopen(&core, false)
}

fn field(core: &mut DocumentCore, at: usize, name: &str) {
    core.insert_click_here_field_at(0, 0, at, "안내", "", name, true)
        .unwrap();
}

fn fill(core: &mut DocumentCore, at: usize, value: &str) {
    assert!(core.set_active_field(0, 0, at));
    core.insert_text_native(0, 0, at, value).unwrap();
    core.clear_active_field();
}

/// 문서 순서의 필드 `이름[시작,끝]=값`.
fn fields(core: &DocumentCore) -> String {
    let fields: Value = serde_json::from_str(&core.get_field_list_json()).unwrap();
    fields
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            format!(
                "{}[{},{}]={}",
                f["name"].as_str().unwrap_or(""),
                f["startCharIdx"],
                f["endCharIdx"],
                f["value"].as_str().unwrap_or("")
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// 글, 누름틀 밖 조판 부호와 그 글자 자리, 필드.
fn state(core: &DocumentCore) -> String {
    let para = &core.document().sections[0].paragraphs[0];
    let positions = para.control_text_positions();
    let controls: Vec<String> = para
        .controls
        .iter()
        .zip(&positions)
        .filter_map(|(control, at)| {
            let name = match control {
                Control::Footnote(_) => "fn",
                Control::Shape(_) => "shape",
                Control::Bookmark(_) => "bookmark",
                Control::NewNumber(_) => "nwno",
                Control::AutoNumber(_) => "atno",
                _ => return None,
            };
            Some(format!("{name}@{at}"))
        })
        .collect();
    format!("{} {} | {}", para.text, controls.join(","), fields(core))
}

fn assert_saved(core: &DocumentCore, expected: &str) {
    assert_eq!(state(core), expected, "편집 직후");
    for hwpx in [false, true] {
        assert_eq!(
            state(&reopen(core, hwpx)),
            expected,
            "{} 저장·재열기",
            if hwpx { "HWPX" } else { "HWP" }
        );
    }
}

fn new_number(core: &mut DocumentCore, at: usize) {
    core.insert_new_number_native(0, 0, at, 2).unwrap();
}

fn page_number(core: &mut DocumentCore, at: usize) {
    core.insert_auto_number_at(0, 0, at, AutoNumberType::Page)
        .unwrap();
}

fn shape(core: &mut DocumentCore, at: usize) {
    core.create_shape_control_native(
        0,
        0,
        at,
        3000,
        3000,
        20000,
        15000,
        false,
        "InFrontOfText",
        "rectangle",
        false,
        false,
        &[],
    )
    .unwrap();
}

/// 새 번호·자동 번호처럼 숨은 슬롯이 있는 문단에서도 누름틀을 넣고 지운다.
#[test]
fn insert_and_remove_next_to_number_controls() {
    let mut core = build("앞 뒤끝", |core| {
        field(core, 2, "A");
        fill(core, 2, "값");
        new_number(core, 5);
    });
    assert_eq!(state(&core), "앞 값뒤끝 nwno@5 | A[2,3]=값");
    field(&mut core, 4, "N");
    assert_saved(&core, "앞 값뒤끝 nwno@5 | A[2,3]=값 N[4,4]=");
    core.remove_field_at(0, 0, 2).unwrap();
    assert_saved(&core, "앞 뒤끝 nwno@4 | N[3,3]=");

    let mut core = build("앞 뒤끝", |core| {
        page_number(core, 3);
        field(core, 1, "A");
        fill(core, 1, "값");
    });
    assert_eq!(state(&core), "앞값 뒤 끝 atno@4 | A[1,2]=값");
    field(&mut core, 5, "N");
    assert_saved(&core, "앞값 뒤 끝 atno@4 | A[1,2]=값 N[5,5]=");
    core.remove_field_at(0, 0, 1).unwrap();
    assert_saved(&core, "앞 뒤 끝 atno@3 | N[4,4]=");
}

/// 내용에 쪽 번호가 든 누름틀을 지우면 그 번호도 내용과 함께 지운다. 누름틀 끝에 넣은 번호는 밖에 둔다.
#[test]
fn remove_field_holding_page_number() {
    let mut core = build("앞 뒤끝", |core| {
        field(core, 1, "A");
        fill(core, 1, "가나");
        page_number(core, 2);
        page_number(core, 4);
        new_number(core, 7);
    });
    assert_eq!(
        state(&core),
        "앞가 나  뒤끝 atno@2,atno@4,nwno@7 | A[1,4]=가 나"
    );
    core.remove_field_at(0, 0, 1).unwrap();
    assert_saved(&core, "앞  뒤끝 atno@1,nwno@4 | ");
}

/// 하이퍼링크가 있는 문단의 누름틀도 지운다.
#[test]
fn remove_next_to_hyperlink() {
    let mut core = build("앞 뒤끝", |core| {
        core.insert_hyperlink_native(&HyperlinkTarget::body(0, 0), 3, 4, "https://a.example")
            .unwrap();
        field(core, 1, "A");
        fill(core, 1, "값");
    });
    assert_eq!(state(&core), "앞값 뒤끝  | A[1,2]=값 [4,5]=끝");
    core.remove_field_at(0, 0, 1).unwrap();
    assert_saved(&core, "앞 뒤끝  | [3,4]=끝");
}

/// 다른 필드를 품은 누름틀을 지우면 안쪽 필드도 내용째 지운다. 바깥 이웃은 남긴다.
#[test]
fn remove_field_with_nested_fields() {
    let mut core = build("앞 뒤끝", |core| {
        field(core, 1, "A");
        fill(core, 1, "가나다");
        field(core, 2, "B");
        fill(core, 2, "속");
        field(core, 3, "C");
        field(core, 6, "D");
    });
    assert_eq!(
        state(&core),
        "앞가속나다 뒤끝  | B[2,3]=속 C[3,3]= A[1,5]=가속나다 D[6,6]="
    );
    core.remove_field_at(0, 0, 1).unwrap();
    assert_saved(&core, "앞 뒤끝  | D[2,2]=");
}

/// 문단 맨 앞의 빈 누름틀 뒤에 누름틀이 있어도, 그 문단에 넣고 입력하면 모두 제자리에 남는다.
#[test]
fn empty_field_at_paragraph_start_keeps_following_fields() {
    let mut core = build("앞 뒤끝", |core| {
        field(core, 0, "A");
        field(core, 2, "B");
    });
    fill(&mut core, 2, "값");
    assert_saved(&core, "앞 값뒤끝  | A[0,0]= B[2,3]=값");
    core.insert_text_native(0, 0, 1, "새").unwrap();
    assert_saved(&core, "앞새 값뒤끝  | A[0,0]= B[3,4]=값");

    let mut core = build("앞 뒤끝", |core| field(core, 0, "A"));
    field(&mut core, 2, "N");
    fill(&mut core, 2, "값");
    assert_saved(&core, "앞 값뒤끝  | A[0,0]= N[2,3]=값");

    // 맨 앞 누름틀을 지워 빈 누름틀이 맨 앞에 와도 뒤 누름틀은 제자리다.
    let mut core = build("앞 뒤끝", |core| {
        field(core, 0, "A");
        fill(core, 0, "값");
        field(core, 1, "B");
        field(core, 4, "C");
    });
    assert_eq!(state(&core), "값앞 뒤끝  | A[0,1]=값 B[1,1]= C[4,4]=");
    core.remove_field_at(0, 0, 0).unwrap();
    assert_saved(&core, "앞 뒤끝  | B[0,0]= C[3,3]=");
    fill(&mut core, 3, "다");
    core.insert_text_native(0, 0, 1, "새").unwrap();
    assert_saved(&core, "앞새 뒤다끝  | B[0,0]= C[4,5]=다");
    fill(&mut core, 0, "가");
    assert_saved(&core, "가앞새 뒤다끝  | B[0,1]=가 C[5,6]=다");
}

/// 각주·책갈피가 있는 문단에 누름틀을 넣고 입력해도 조판 부호가 제자리를 지킨다.
#[test]
fn field_next_to_other_controls_keeps_them_while_typing() {
    let mut core = build("앞 뒤끝", |core| {
        core.insert_footnote_native(0, 0, 3).map(|_| ()).unwrap()
    });
    field(&mut core, 1, "N");
    fill(&mut core, 1, "값");
    core.insert_text_native(0, 0, 0, "새").unwrap();
    core.insert_text_native(0, 0, 6, "끝").unwrap();
    assert_saved(&core, "새앞값 뒤끝끝 fn@5 | N[2,3]=값");

    let mut core = build("앞 뒤끝", |core| {
        core.add_bookmark_native(0, 0, 3, "책갈피").unwrap();
    });
    field(&mut core, 1, "N");
    fill(&mut core, 1, "값");
    core.insert_text_native(0, 0, 0, "새").unwrap();
    assert_saved(&core, "새앞값 뒤끝 bookmark@5 | N[2,3]=값");
}

/// 누름틀 문단에 넣은 도형은 그 뒤 입력에도 글자 자리를 지킨다.
#[test]
fn shape_in_field_paragraph_keeps_place_while_typing() {
    for (at, expected) in [
        // 떠 있는 도형의 기준 위치는 캐럿이 멈추지 않아 문단 맨 앞에 친 글이 도형 뒤에 붙는다
        // (한/글 12.30 실측: 누름틀이 있든 없든, 글 앞으로·어울림 모두 같다).
        (0, "새앞더값 뒤끝 shape@0 | N[2,4]=더값"),
        // 누름틀 시작 자리 도형은 누름틀 안 첫 개체다. 누름틀 첫 캐럿 자리는 그 기준 위치 뒤라
        // 누름틀에 친 글도 도형 뒤에 붙는다(한/글 12.30 실측: 누름틀 안 → 두 번째 자리에서 친 글).
        (1, "새앞더값 뒤끝 shape@2 | N[2,4]=더값"),
        (4, "새앞더값 뒤끝 shape@6 | N[2,4]=더값"),
    ] {
        let mut core = build("앞 뒤끝", |core| {
            field(core, 1, "N");
            fill(core, 1, "값");
        });
        shape(&mut core, at);
        core.insert_text_native(0, 0, 0, "새").unwrap();
        fill(&mut core, 2, "더");
        assert_saved(&core, expected);
    }
}
