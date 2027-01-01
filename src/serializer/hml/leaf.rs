//! 문단을 품지 않는 컨트롤(책갈피·새 번호·쪽 번호·감추기·찾아보기·덧말·글자 겹침)의 쓰기.

use crate::model::control::{Control, PageStartsOn};
use crate::parser::hml::names;

use super::body::auto_number_type_name;
use super::xml::XmlWriter;

/// HML로 다시 만들 수 없는 값이 있으면 `Some(false)`, 이 모듈이 쓰지 않는 컨트롤이면 `None`.
pub(super) fn is_representable(control: &Control) -> Option<bool> {
    let valid = |value: &str| super::raw_fragment::validate_xml_chars(value).is_ok();
    Some(match control {
        Control::Bookmark(bookmark) => valid(&bookmark.name),
        Control::NewNumber(_) | Control::PageNumCtrl(_) | Control::PageHide(_) => true,
        Control::PageNumberPos(number) => {
            names::number_format_name(number.format).is_some()
                && names::page_number_position_name(number.position).is_some()
                && (number.user_symbol, number.prefix_char, number.suffix_char)
                    == ('\0', '\0', '\0')
        }
        Control::IndexMark(mark) => valid(&mark.first_key) && valid(&mark.second_key),
        Control::Ruby(ruby) => {
            ruby.pos_type <= 1
                && names::ruby_align_name(ruby.align).is_some()
                && valid(&ruby.main_text)
                && valid(&ruby.ruby_text)
        }
        Control::CharOverlap(overlap) => {
            !overlap.hwp_wire_chars && valid(&overlap.chars.iter().collect::<String>())
        }
        _ => return None,
    })
}

/// 이 모듈의 컨트롤이면 쓰고 `true` 를 돌려준다.
pub(super) fn write(writer: &mut XmlWriter, control: &Control) -> bool {
    match control {
        Control::Bookmark(bookmark) => {
            writer.empty("BOOKMARK", &[("Name", bookmark.name.clone())]);
        }
        Control::NewNumber(number) => writer.empty(
            "NEWNUM",
            &[
                ("Number", number.number.to_string()),
                (
                    "NumberType",
                    auto_number_type_name(number.number_type).into(),
                ),
            ],
        ),
        Control::PageNumberPos(number) => {
            let mut attributes = vec![
                (
                    "FormatType",
                    names::number_format_name(number.format)
                        .unwrap_or("Digit")
                        .to_string(),
                ),
                (
                    "Pos",
                    names::page_number_position_name(number.position)
                        .unwrap_or("None")
                        .to_string(),
                ),
            ];
            if number.dash_char != '\0' {
                attributes.push(("SideChar", number.dash_char.to_string()));
            }
            writer.empty("PAGENUM", &attributes);
        }
        Control::PageNumCtrl(control) => writer.empty(
            "PAGENUMCTRL",
            &[(
                "PageStartsOn",
                match control.page_starts_on {
                    PageStartsOn::Both => "Both",
                    PageStartsOn::Even => "Even",
                    PageStartsOn::Odd => "Odd",
                }
                .into(),
            )],
        ),
        Control::PageHide(hide) => writer.empty(
            "PAGEHIDING",
            &[
                ("HideHeader", hide.hide_header.to_string()),
                ("HideFooter", hide.hide_footer.to_string()),
                ("HideMasterPage", hide.hide_master_page.to_string()),
                ("HideBorder", hide.hide_border.to_string()),
                ("HideFill", hide.hide_fill.to_string()),
                ("HidePageNum", hide.hide_page_num.to_string()),
            ],
        ),
        Control::IndexMark(mark) => {
            writer.open("INDEXMARK", &[]);
            write_text(writer, "KEYFIRST", &mark.first_key);
            if !mark.second_key.is_empty() {
                write_text(writer, "KEYSECOND", &mark.second_key);
            }
            writer.close("INDEXMARK");
        }
        Control::Ruby(ruby) => {
            let position = if ruby.pos_type == 1 { "Bottom" } else { "Top" };
            writer.open(
                "DUTMAL",
                &[
                    ("PosType", position.into()),
                    (
                        "Align",
                        names::ruby_align_name(ruby.align)
                            .unwrap_or("Center")
                            .into(),
                    ),
                    ("SizeRatio", ruby.sz_ratio.to_string()),
                    ("Option", ruby.option.to_string()),
                    ("StyleNo", ruby.style_id_ref.to_string()),
                ],
            );
            write_text(writer, "MAINTEXT", &ruby.main_text);
            write_text(writer, "SUBTEXT", &ruby.ruby_text);
            writer.close("DUTMAL");
        }
        Control::CharOverlap(overlap) => {
            writer.open(
                "COMPOSE",
                &[
                    ("CharShapeSize", overlap.char_shape_ids.len().to_string()),
                    ("CharSize", overlap.inner_char_size.to_string()),
                    ("CircleType", overlap.border_type.to_string()),
                    ("ComposeType", overlap.expansion.to_string()),
                ],
            );
            writer.text(&overlap.chars.iter().collect::<String>());
            for id in &overlap.char_shape_ids {
                // 안 쓰는 칸(0xFFFFFFFF)은 한컴처럼 -1로 적는다.
                let id = if *id == u32::MAX {
                    "-1".to_string()
                } else {
                    id.to_string()
                };
                writer.empty("COMPCHARSHAPE", &[("ShapeID", id)]);
            }
            writer.close("COMPOSE");
        }
        _ => return false,
    }
    true
}

fn write_text(writer: &mut XmlWriter, name: &str, text: &str) {
    writer.open(name, &[]);
    writer.text(text);
    writer.close(name);
}
