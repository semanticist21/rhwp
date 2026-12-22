//! 한컴 classic 폼의 공통 글자 배치와 입체 외형.
//!
//! 기준은 정상 form-01의 한컴 PDF다. 저장 10pt 글자, 2px 명암 프레임,
//! 솟은 버튼/들어간 입력 프레임을 유지하고 backend별 여백 추측을 제거한다.
use serde::Serialize;

use super::font_metrics_data::form_caption_box_em;
use super::form_caption::display_form_caption;
use super::layout::{estimate_text_width_exact, resolved_to_text_style};
use super::render_tree::{BoundingBox, FormObjectNode};
use super::style_resolver::{declared_space_advance_em, ResolvedStyleSet};
use super::TextStyle;
use crate::model::control::{FormObject, FormType};

#[derive(Debug, Clone, Serialize)]
pub struct FormAppearance {
    pub font_family: String,
    pub font_size: f64,
    pub bold: bool,
    pub italic: bool,
    pub label_width: f64,
    pub draw_frame: bool,
    /// 명령 단추·입력 상자·콤보 상자의 한컴 BorderType(0 없음, 1 평면, 2 볼록, 3 새김, 4 솟음, 5 들어감).
    pub border_type: u8,
    /// 체크·라디오의 배경 채움. 아이콘 내부 흰색과는 별개의 원본 속성이다.
    pub opaque_background: bool,
    /// 96dpi classic UI pixel을 문서 출력 해상도로 변환한다.
    pub pixel_scale: f64,
    /// 자동 줄 바꿈으로 나눈 캡션의 줄과 그 폭. 줄을 바꾸지 않는 양식은 없다.
    #[serde(skip)]
    pub wrapped_caption: Option<Vec<(String, f64)>>,
    /// 캡션 글꼴의 (어센트, 디센트) em.
    #[serde(skip)]
    pub caption_box: (f64, f64),
}

impl Default for FormAppearance {
    fn default() -> Self {
        Self {
            font_family: "sans-serif".into(),
            font_size: 40.0 / 3.0,
            bold: false,
            italic: false,
            label_width: 0.0,
            draw_frame: true,
            border_type: 4,
            opaque_background: true,
            pixel_scale: 1.0,
            wrapped_caption: None,
            caption_box: (0.85, 0.15),
        }
    }
}

impl FormAppearance {
    pub(crate) fn resolve(
        form: &FormObject,
        styles: &ResolvedStyleSet,
        context_id: u32,
        dpi: f64,
    ) -> Self {
        let follow_context = form
            .properties
            .get("FollowContext")
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let id = if follow_context {
            context_id
        } else {
            form.properties
                .get("CharShapeID")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0)
        };
        let mut style = resolved_to_text_style(styles, id, 0);
        // 양식 글은 문단과 달리 반각이 아니라 글꼴에 든 빈칸 폭으로 쓴다(함초롬바탕 0.3em).
        style.font_space_em =
            declared_space_advance_em(&style.font_family, style.bold, style.italic);
        style.inherited_half_space_em = false;
        let display = FormObjectNode::form_display_text(form);
        let caption = display_form_caption(&form.caption);
        let captioned = matches!(
            form.form_type,
            FormType::PushButton | FormType::CheckBox | FormType::RadioButton
        );
        let label = if captioned {
            caption.as_ref()
        } else {
            display.as_deref().unwrap_or(&form.text)
        };
        let wraps = captioned
            && form
                .properties
                .get("WordWrap")
                .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let mut appearance = Self {
            label_width: estimate_text_width_exact(label, &style),
            font_family: style.font_family.clone(),
            font_size: style.font_size,
            bold: style.bold,
            italic: style.italic,
            draw_frame: !form
                .properties
                .get("DrawFrame")
                .is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("false"))
                && (matches!(form.form_type, FormType::CheckBox | FormType::RadioButton)
                    || form.properties.get("BorderType").is_none_or(|v| v != "0")),
            // 키가 없으면 rhwp 저장기가 쓰는 종류별 기본값(명령 단추 4, 입력·콤보 5)이다.
            border_type: form
                .properties
                .get("BorderType")
                .and_then(|v| v.parse().ok())
                .unwrap_or(match form.form_type {
                    FormType::PushButton => 4,
                    FormType::ComboBox | FormType::Edit => 5,
                    FormType::CheckBox | FormType::RadioButton => 0,
                }),
            opaque_background: form
                .properties
                .get("BackStyle")
                .is_none_or(|v| v != "0" && !v.eq_ignore_ascii_case("TRANSPARENT")),
            pixel_scale: dpi / 96.0,
            wrapped_caption: None,
            caption_box: form_caption_box_em(&style.font_family, style.bold, style.italic),
        };
        if wraps {
            let width = f64::from(form.width) * dpi / 7200.0;
            let area = appearance.caption_area(
                form.form_type,
                BoundingBox::new(0.0, 0.0, width, f64::from(form.height) * dpi / 7200.0),
            );
            appearance.wrapped_caption = Some(wrap_caption(label, area.width, &style));
        }
        appearance
    }

    /// 자동 줄 바꿈 캡션을 두는 자리. 한컴은 이 밖의 글을 자른다.
    fn caption_area(&self, form_type: FormType, b: BoundingBox) -> BoundingBox {
        let s = self.pixel_scale;
        let button = form_type == FormType::PushButton;
        let frame = match self.border_type {
            _ if !button || !self.draw_frame => 0.0,
            1 => 1.0,
            2..=5 => 2.0,
            _ => 0.0,
        };
        let inset = (3.0 + frame) * s;
        let left = if button { inset } else { ICON_CAPTION_X * s };
        BoundingBox::new(
            b.x + left,
            b.y + inset,
            (b.width - left - inset).max(0.0),
            (b.height - 2.0 * inset).max(0.0),
        )
    }
}

/// 체크·라디오 아이콘 왼쪽 끝에서 캡션까지의 거리(UI pixel).
const ICON_CAPTION_X: f64 = 40.0 / 3.0 + 4.0;

/// 한컴 12.30처럼 낱말과 상관없이 폭을 넘는 글자에서 줄을 바꾼다. 빈칸도 줄 처음과 끝에 그대로 남고,
/// 폭보다 넓은 글자는 한 줄에 하나씩 놓인다.
fn wrap_caption(text: &str, width: f64, style: &TextStyle) -> Vec<(String, f64)> {
    let mut lines: Vec<(String, f64)> = Vec::new();
    if width <= 0.0 {
        return lines;
    }
    for ch in text.chars() {
        if let Some((line, used)) = lines.last_mut() {
            line.push(ch);
            let next = estimate_text_width_exact(line, style);
            if next <= width {
                *used = next;
                continue;
            }
            line.pop();
        }
        let line = ch.to_string();
        let used = estimate_text_width_exact(&line, style);
        lines.push((line, used));
    }
    lines
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FormPrimitive {
    Rect {
        bbox: BoundingBox,
        color: String,
    },
    Circle {
        x: f64,
        y: f64,
        radius: f64,
        color: String,
    },
    Polyline {
        points: Vec<[f64; 2]>,
        color: String,
        width: f64,
        closed: bool,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormLabel {
    pub text: String,
    pub x: f64,
    /// 세 backend와 CanvasKit에서 그대로 사용하는 절대 기준선.
    pub baseline: f64,
    pub font_family: String,
    pub font_size: f64,
    pub bold: bool,
    pub italic: bool,
    pub color: String,
}

/// 자동 줄 바꿈으로 여러 줄이 된 캡션. `clip` 밖의 글은 그리지 않는다.
#[derive(Debug, Clone, Serialize)]
pub struct WrappedCaption {
    pub clip: BoundingBox,
    pub lines: Vec<FormLabel>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FormDrawing {
    pub primitives: Vec<FormPrimitive>,
    /// 한 줄 글. 자동 줄 바꿈 캡션이면 없고 `wrapped`에 있다.
    pub label: Option<FormLabel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wrapped: Option<WrappedCaption>,
}

impl FormDrawing {
    pub fn labels(&self) -> impl Iterator<Item = &FormLabel> {
        self.label
            .iter()
            .chain(self.wrapped.iter().flat_map(|caption| &caption.lines))
    }
}

fn rect(out: &mut Vec<FormPrimitive>, b: BoundingBox, color: &str) {
    if b.width > 0.0 && b.height > 0.0 {
        out.push(FormPrimitive::Rect {
            bbox: b,
            color: color.into(),
        });
    }
}

/// 양식 테두리의 밝은 두 색과 옅은 어두운 색. 가장 어두운 색(#404040)은 배경과 상관없다.
struct EdgeColors {
    l1: String,
    l2: String,
    d2: String,
}

impl EdgeColors {
    /// 한컴 12.30 Mac은 배경색의 색상·채도를 두고 명도만 바꾼다. 색상·명도·채도를 0~240 정수로 버림한 뒤
    /// 명도를 흰색까지의 3/4·1/2 자리로 밝히고 2/3로 어둡게 한다. 배경 36가지를 인쇄한 PDF의 색과 같다
    /// (#FFE0C0의 두 색만 한 단계 다르다).
    fn of(back_color: &str) -> Self {
        const M: i32 = 240;
        let rgb = back_color
            .strip_prefix('#')
            .filter(|hex| hex.len() == 6)
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .unwrap_or(0xf0f0f0);
        let [r, g, b] = [rgb >> 16, rgb >> 8, rgb].map(|v| (v & 0xff) as i32);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let (sum, delta) = (max + min, max - min);
        let lightness = sum * M / 510;
        let (hue, saturation) = if delta == 0 {
            (0, 0)
        } else {
            let (sector, diff) = if max == r {
                (0, g - b)
            } else if max == g {
                (2, b - r)
            } else {
                (4, r - g)
            };
            (
                ((sector * delta + diff) * (M / 6))
                    .div_euclid(delta)
                    .rem_euclid(M),
                delta * M / if sum <= 255 { sum } else { 510 - sum },
            )
        };
        let color = |lightness: i32| {
            let [h, l, s] = [hue, lightness, saturation].map(f64::from);
            let (h, l, s) = (h / 40.0, l / 240.0, s / 240.0);
            let high = if l <= 0.5 {
                l * (1.0 + s)
            } else {
                l + s - l * s
            };
            let low = 2.0 * l - high;
            let channel = |shift: f64| {
                let h = (h + shift).rem_euclid(6.0);
                let value = if h < 1.0 {
                    low + (high - low) * h
                } else if h < 3.0 {
                    high
                } else if h < 4.0 {
                    low + (high - low) * (4.0 - h)
                } else {
                    low
                };
                // 버림이 한컴과 같다. 정확한 정수가 이진 오차로 한 단계 내려가지 않게만 한다.
                (value * 255.0 + 1e-9) as u8
            };
            format!(
                "#{:02x}{:02x}{:02x}",
                channel(2.0),
                channel(0.0),
                channel(-2.0)
            )
        };
        Self {
            l1: color(lightness + (M - lightness) * 3 / 4),
            l2: color((lightness + M) / 2),
            d2: color(lightness * 2 / 3),
        }
    }
}

/// 한컴 BorderType의 테두리. 번호 순서는 한컴 12.30 HwpApp의 이름표(None·Flat·Bump·Etched·Raised·Sunken)이고,
/// 각 겹의 좌상/우하 색은 한컴 12.30 Mac PDF와 같다. 6 이상은 한컴처럼 그리지 않는다.
fn border(out: &mut Vec<FormPrimitive>, b: BoundingBox, s: f64, kind: u8, edges: &EdgeColors) {
    const D1: &str = "#404040";
    let EdgeColors { l1, l2, d2 } = edges;
    let (l1, l2, d2) = (l1.as_str(), l2.as_str(), d2.as_str());
    let rings: &[[&str; 2]] = match kind {
        1 => &[[D1, D1]],
        2 => &[[l2, D1], [D1, l2]],
        3 => &[[d2, l1], [l1, d2]],
        4 => &[[l1, D1], [l2, d2]],
        5 => &[[d2, l1], [D1, l2]],
        _ => &[],
    };
    for (i, [light, dark]) in rings.iter().enumerate() {
        let d = i as f64 * s;
        let x = b.x + d;
        let y = b.y + d;
        let w = b.width - 2.0 * d;
        let h = b.height - 2.0 * d;
        rect(out, BoundingBox::new(x, y, w - s, s), light);
        rect(out, BoundingBox::new(x, y, s, h - s), light);
        rect(out, BoundingBox::new(x + w - s, y, s, h), dark);
        rect(out, BoundingBox::new(x, y + h - s, w, s), dark);
    }
}

fn arc(out: &mut Vec<FormPrimitive>, x: f64, y: f64, r: f64, start: f64, color: &str, width: f64) {
    let points = (0..=20)
        .map(|i| {
            let angle = start + std::f64::consts::PI * i as f64 / 20.0;
            [x + r * angle.cos(), y + r * angle.sin()]
        })
        .collect();
    out.push(FormPrimitive::Polyline {
        points,
        color: color.into(),
        width,
        closed: false,
    });
}

/// 고정 bbox 안에서 UI 외형과 label 원점을 함께 만든다. 모델 선택값/본문 흐름은 바꾸지 않는다.
pub fn form_drawing(form: &FormObjectNode, b: BoundingBox) -> FormDrawing {
    let mut out = Vec::new();
    if b.width <= 0.0 || b.height <= 0.0 {
        return FormDrawing {
            primitives: out,
            label: None,
            wrapped: None,
        };
    }
    let a = &form.appearance;
    let s = a.pixel_scale;
    let cy = b.y + b.height / 2.0;
    let mut tx = b.x + 3.0 * s;
    let edges = EdgeColors::of(&form.back_color);
    let caption = display_form_caption(&form.caption);
    let text = match form.form_type {
        FormType::PushButton | FormType::CheckBox | FormType::RadioButton => caption.as_ref(),
        _ => form.display_or_text(),
    };
    match form.form_type {
        FormType::PushButton => {
            rect(&mut out, b, &form.back_color);
            if a.draw_frame {
                border(&mut out, b, s, a.border_type, &edges);
            }
            // 한컴 12.30은 캡션이 단추보다 길면 가운데가 아니라 앞부분부터 보인다.
            tx = (b.x + (b.width - a.label_width) / 2.0).max(b.x + 3.0 * s);
        }
        FormType::Edit | FormType::ComboBox => {
            rect(&mut out, b, &form.back_color);
            if a.draw_frame {
                border(&mut out, b, s, a.border_type, &edges);
            }
            if form.form_type == FormType::ComboBox {
                // classic dropdown 버튼은 프레임 안쪽에 놓이며 17 UI pixels 폭이다.
                let bw = (17.0 * s).min((b.width - 4.0 * s).max(0.0));
                let button = BoundingBox::new(
                    b.x + b.width - 2.0 * s - bw,
                    b.y + 2.0 * s,
                    bw,
                    b.height - 4.0 * s,
                );
                rect(&mut out, button, &form.back_color);
                if a.draw_frame {
                    border(&mut out, button, s, 4, &edges);
                }
                let cx = button.x + button.width / 2.0;
                out.push(FormPrimitive::Polyline {
                    points: vec![[cx - 2.0 * s, cy - s], [cx + 2.0 * s, cy - s], [cx, cy + s]],
                    color: "#000000".into(),
                    width: 0.0,
                    closed: true,
                });
            }
        }
        FormType::CheckBox => {
            if a.opaque_background {
                rect(&mut out, b, &form.back_color);
            }
            let size = (13.0 * s).min(b.height).min(b.width);
            let icon = BoundingBox::new(b.x, cy - size / 2.0, size, size);
            rect(&mut out, icon, "#ffffff");
            if a.draw_frame {
                // 한컴 아이콘의 선 색은 배경색을 따르지 않는다.
                border(
                    &mut out,
                    icon,
                    s,
                    5,
                    &EdgeColors {
                        l1: "#fafafa".into(),
                        l2: "#f6f6f6".into(),
                        d2: "#a0a0a0".into(),
                    },
                );
            }
            if form.value != 0 {
                out.push(FormPrimitive::Polyline {
                    points: vec![
                        [icon.x + 3.0 * s, cy],
                        [icon.x + 5.0 * s, cy + 2.0 * s],
                        [icon.x + 10.0 * s, cy - 3.0 * s],
                    ],
                    color: form.fore_color.clone(),
                    width: 2.0 * s,
                    closed: false,
                });
            }
            tx = b.x + ICON_CAPTION_X * s;
        }
        FormType::RadioButton => {
            if a.opaque_background {
                rect(&mut out, b, &form.back_color);
            }
            let r = (5.0 * s).min(b.height / 2.0).min(b.width / 2.0);
            let cx = b.x + r;
            out.push(FormPrimitive::Circle {
                x: cx,
                y: cy,
                radius: r,
                color: "#ffffff".into(),
            });
            if a.draw_frame {
                arc(
                    &mut out,
                    cx,
                    cy,
                    r - s / 2.0,
                    -std::f64::consts::FRAC_PI_4,
                    "#a0a0a0",
                    s,
                );
                arc(
                    &mut out,
                    cx,
                    cy,
                    r - s / 2.0,
                    3.0 * std::f64::consts::FRAC_PI_4,
                    "#a0a0a0",
                    s,
                );
                arc(
                    &mut out,
                    cx,
                    cy,
                    r - 1.5 * s,
                    -std::f64::consts::FRAC_PI_4,
                    "#f6f6f6",
                    s,
                );
                arc(
                    &mut out,
                    cx,
                    cy,
                    r - 1.5 * s,
                    3.0 * std::f64::consts::FRAC_PI_4,
                    "#404040",
                    s,
                );
            }
            if form.value != 0 {
                out.push(FormPrimitive::Circle {
                    x: cx,
                    y: cy,
                    radius: r / 2.0,
                    color: form.fore_color.clone(),
                });
            }
            tx = b.x + ICON_CAPTION_X * s;
        }
    }
    let label = |text: &str, x: f64, baseline: f64| FormLabel {
        text: text.into(),
        x,
        baseline,
        font_family: a.font_family.clone(),
        font_size: a.font_size,
        bold: a.bold,
        italic: a.italic,
        color: if form.enabled {
            form.fore_color.clone()
        } else {
            "#a0a0a0".into()
        },
    };
    let (ascent, descent) = a.caption_box;
    let Some(wrapped) = &a.wrapped_caption else {
        // 한 줄도 아래의 줄 상자를 세로 가운데에 둔 자리다. 굴림·바탕은 중심 + 0.35em,
        // 함초롬바탕은 0.27em이다. 콤보·입력 상자는 재지 않아 0.35em으로 둔다.
        let drop = match form.form_type {
            FormType::ComboBox | FormType::Edit => 0.35,
            _ => 0.5 - descent,
        };
        return FormDrawing {
            primitives: out,
            label: (!text.is_empty()).then(|| label(text, tx, cy + a.font_size * drop)),
            wrapped: None,
        };
    };
    // 한컴의 캡션 한 줄은 글꼴 상자에 em을 넘는 만큼(내부 여유)을 한 번 더 더한 높이다.
    // 함초롬바탕 1.6em, 맑은 고딕 1.66em, 굴림 1em이고 문단의 줄 간격과 상관없다.
    let pitch = a.font_size * (2.0 * (ascent + descent) - 1.0);
    let clip = a.caption_area(form.form_type, b);
    // 줄 묶음을 세로 가운데에 두되, 자리보다 길면 첫 줄부터 보인다.
    let block = pitch * wrapped.len() as f64;
    let top = clip.y + ((clip.height - block) / 2.0).max(0.0);
    let lines = wrapped
        .iter()
        .enumerate()
        .map(|(i, (text, width))| {
            let x = if form.form_type == FormType::PushButton {
                clip.x + (clip.width - width) / 2.0
            } else {
                clip.x
            };
            label(text, x, top + pitch * i as f64 + a.font_size * ascent)
        })
        .take_while(|line| line.baseline - a.font_size * ascent < clip.y + clip.height)
        .collect();
    FormDrawing {
        primitives: out,
        label: None,
        wrapped: Some(WrappedCaption { clip, lines }),
    }
}
