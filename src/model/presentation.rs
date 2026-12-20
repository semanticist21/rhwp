//! 구역 프레젠테이션 설정. HWPX에서는 secPr 자식, HWP에서는 구역 정의의 CTRL_DATA다.

use super::style::{Fill, FillType, GradientFill, ImageFill, ImageFillMode, SolidFill};

// OWPML PRESENTATIONEFFECTS의 저장 번호 순서. 한컴의 철자(cutton)도 그대로 쓴다.
const EFFECTS: [&str; 20] = [
    "none",
    "overLeft",
    "overRight",
    "overUp",
    "overDown",
    "rectOut",
    "rectIn",
    "blindLeft",
    "blindRight",
    "blindUp",
    "blindDown",
    "cuttonHorzOut",
    "cuttonHorzIn",
    "cuttonVertOut",
    "cuttonVertIn",
    "moveLeft",
    "moveRight",
    "moveUp",
    "moveDown",
    "random",
];

// 한컴 12.30 구역 정의에 붙은 ParameterSet 0x021b의 프레젠테이션 자식.
const HEADER: [u16; 6] = [0x021b, 1, 0, 0x0219, 0x8000, 0x0219];

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Presentation {
    pub effect: String,
    /// 내장 효과음은 HWPX 파서의 정규 참조(image + BinData 순번)로 두고, 알 수 없는 이름은 보존한다.
    pub sound_id_ref: String,
    pub invert_text: bool,
    pub auto_show: bool,
    pub show_time: u32,
    pub new_section: bool,
    pub fill: Fill,
}

impl Default for Presentation {
    fn default() -> Self {
        Self {
            effect: "none".into(),
            sound_id_ref: String::new(),
            invert_text: false,
            auto_show: false,
            show_time: 1,
            new_section: false,
            fill: Fill::default(),
        }
    }
}

impl Presentation {
    pub(crate) fn sound_bin_id(&self) -> Option<u16> {
        self.sound_id_ref
            .strip_prefix("image")?
            .parse()
            .ok()
            .filter(|&id| id > 0)
    }

    /// 원본 레코드는 문단이 소유한다. 여기서는 찾아가기와 HWPX 내보내기에 필요한 설정을 읽는다.
    pub(crate) fn from_ctrl_data(data: &[u8]) -> Option<Box<Self>> {
        let mut words = data
            .chunks_exact(2)
            .map(|v| u16::from_le_bytes([v[0], v[1]]));
        if !words.by_ref().take(HEADER.len()).eq(HEADER) {
            return None;
        }
        let mut settings = Self::default();
        let count = words.next()?;
        words.next()?;
        for _ in 0..count {
            let (id, kind) = (words.next()?, words.next()?);
            if (id, kind) == (BRUSH, 0x8000) {
                settings.fill = read_brush(&mut words)?;
                continue;
            }
            let value = number(&mut words, kind)?;
            match id {
                0x4000 => {
                    settings.effect = EFFECTS.get(value as usize).unwrap_or(&"none").to_string()
                }
                0x4001 if kind == 0x8002 && value != 0 => {
                    settings.sound_id_ref = format!("image{value}");
                }
                0x4002 => settings.invert_text = value != 0,
                0x4003 => settings.auto_show = value != 0,
                0x4004 => settings.new_section = value != 0,
                0x4005 => settings.show_time = value,
                _ => {}
            }
        }
        (count > 0).then(|| Box::new(settings))
    }

    /// HWPX에서 온 설정만 HWP5 레코드로 옮긴다. HWP에서 온 원본은 덮어쓰지 않는다.
    pub(crate) fn ctrl_data(&self) -> Vec<u8> {
        let mut data = Vec::with_capacity(130);
        write(&mut data, &HEADER);
        let fill =
            self.fill.solid.is_some() || self.fill.image.is_some() || self.fill.gradient.is_some();
        let sound = self.sound_bin_id();
        write(
            &mut data,
            &[5 + u16::from(fill) + u16::from(sound.is_some()), 0],
        );
        item(&mut data, 0x4004, 9, self.new_section.into());
        item(&mut data, 0x4005, 9, self.show_time);
        item(&mut data, 0x4003, 5, self.auto_show.into());
        item(&mut data, 0x4002, 5, self.invert_text.into());
        if let Some(id) = sound {
            write(&mut data, &[0x4001, 0x8002, id]);
        }
        let effect = EFFECTS
            .iter()
            .position(|&name| name == self.effect)
            .unwrap_or(0);
        item(&mut data, 0x4000, 9, effect as u32);
        write_brush(&mut data, &self.fill);
        data
    }
}

// ParameterSet 0x0266은 단색, 그림, 그러데이션에 따라 항목 종류와 순서가 다르다.
const BRUSH: u16 = 0x0266;
const STOPS: usize = 10;

fn number(words: &mut impl Iterator<Item = u16>, kind: u16) -> Option<u32> {
    if kind == 0x8002 {
        return words.next().map(u32::from);
    }
    (2..=9).contains(&kind).then_some(())?;
    Some(u32::from(words.next()?) | (u32::from(words.next()?) << 16))
}

fn read_brush(words: &mut impl Iterator<Item = u16>) -> Option<Fill> {
    if words.next()? != BRUSH {
        return None;
    }
    let size = words.next()?;
    words.next()?;
    let mut fill = Fill::default();
    let mut solid = SolidFill::default();
    let mut image = ImageFill::default();
    let mut grad = GradientFill::default();
    let mut color_count = 0;
    let mut paint = 0;
    for _ in 0..size {
        let (id, kind) = (words.next()?, words.next()?);
        if kind == 0x8001 {
            let count = words.next()?;
            words.next()?;
            for i in 0..count {
                let kind = words.next()?;
                let value = number(words, kind)?;
                if usize::from(i) < STOPS {
                    match id {
                        0x4008 => grad.colors.push(value),
                        0x4009 => grad.positions.push(value as i32),
                        _ => {}
                    }
                }
            }
            continue;
        }
        let value = number(words, kind)?;
        match id {
            0x4001 => paint = value,
            0x4002 => grad.gradient_type = value as i16,
            0x4003 => grad.angle = value as i16,
            0x4004 => grad.center_x = value as i16,
            0x4005 => grad.center_y = value as i16,
            0x4006 => grad.blur = value as i16,
            0x4007 => color_count = value as usize,
            0x400a => grad.step_center = value as u8,
            0x400b | 0x4018 | 0x4033 => fill.alpha = value as u8,
            0x4014 => solid.background_color = value,
            0x4015 => solid.pattern_color = value,
            0x4016 => solid.pattern_type = value as i32,
            0x401e => image.bin_data_id = value as u16,
            0x4020 => image.effect = value as u8,
            0x4021 => image.contrast = value as i8,
            0x4022 => image.brightness = value as i8,
            0x4024 => image.fill_mode = ImageFillMode::from_hwp(value as u8),
            _ => {}
        }
    }
    match paint {
        1 => {
            fill.fill_type = FillType::Solid;
            fill.solid = Some(solid);
        }
        2 => {
            fill.fill_type = FillType::Image;
            fill.image = Some(image);
        }
        4 => {
            grad.colors.truncate(color_count);
            grad.positions.truncate(color_count);
            if grad.positions.iter().all(|&v| v == 0) {
                grad.positions.clear();
            }
            fill.fill_type = FillType::Gradient;
            fill.gradient = Some(grad);
        }
        _ => {}
    }
    Some(fill)
}

fn write(data: &mut Vec<u8>, words: &[u16]) {
    data.extend(words.iter().flat_map(|n| n.to_le_bytes()));
}

fn item(data: &mut Vec<u8>, id: u16, kind: u16, value: u32) {
    write(data, &[id, kind]);
    data.extend(value.to_le_bytes());
}

fn write_brush(data: &mut Vec<u8>, fill: &Fill) {
    let paint = if let Some(grad) = &fill.gradient {
        write(data, &[BRUSH, 0x8000, BRUSH, 14, 0]);
        item(data, 0x400b, 6, fill.alpha.into());
        item(data, 0x400a, 6, grad.step_center.into());
        // 한컴은 사용하지 않는 색과 위치도 0으로 채운 열 칸짜리 배열로 쓴다.
        for id in [0x4009, 0x4008] {
            write(data, &[id, 0x8001, STOPS as u16, 0]);
            for i in 0..STOPS {
                let value = if id == 0x4009 {
                    grad.positions.get(i).map(|&v| v as u32)
                } else {
                    grad.colors.get(i).copied()
                };
                write(data, &[5]);
                data.extend(value.unwrap_or_default().to_le_bytes());
            }
        }
        item(data, 0x4007, 5, grad.colors.len().min(STOPS) as u32);
        item(data, 0x4006, 5, grad.blur as u32);
        item(data, 0x4005, 5, grad.center_y as u32);
        item(data, 0x4004, 5, grad.center_x as u32);
        item(data, 0x4003, 5, grad.angle as u32);
        item(data, 0x4002, 5, grad.gradient_type as u32);
        item(data, 0x4001, 9, 4);
        4
    } else if let Some(img) = &fill.image {
        write(data, &[BRUSH, 0x8000, BRUSH, 11, 0]);
        item(data, 0x4001, 9, 2);
        item(data, 0x401f, 6, 1);
        write(data, &[0x401e, 0x8002, img.bin_data_id]);
        item(data, 0x4024, 5, img.fill_mode.hwp_value().into());
        let (bright, contrast) = img.display_brightness_contrast();
        item(data, 0x4022, 2, contrast as u32);
        item(data, 0x4021, 2, bright as u32);
        item(data, 0x4020, 6, img.effect.into());
        2
    } else if let Some(solid) = &fill.solid {
        write(data, &[BRUSH, 0x8000, BRUSH, 8, 0]);
        item(data, 0x4001, 9, 1);
        item(data, 0x4018, 6, fill.alpha.into());
        item(data, 0x4016, 5, solid.pattern_type as u32);
        item(data, 0x4015, 9, solid.pattern_color);
        item(data, 0x4014, 9, solid.background_color);
        1
    } else {
        return;
    };
    item(data, 0x402f, 6, u32::from(paint == 1));
    item(data, 0x4031, 6, u32::from(paint == 2));
    if paint == 2 {
        item(data, 0x4033, 6, fill.alpha.into());
    }
    item(data, 0x4030, 6, u32::from(paint == 4));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presentation_sound_is_a_binary_reference_before_the_effect() {
        // 한컴 12.30이 그림과 WAV를 함께 저장한 문서에서 BIN0002.wav는 순번 2다.
        let value = Presentation {
            sound_id_ref: "image2".into(),
            ..Presentation::default()
        };
        let raw = value.ctrl_data();
        assert_eq!(&raw[48..56], &[1, 0x40, 2, 0x80, 2, 0, 0, 0x40]);
        assert_eq!(*Presentation::from_ctrl_data(&raw).unwrap(), value);
    }

    #[test]
    fn presentation_background_parameter_sets_match_hancom() {
        // 한컴 한글 12.30에서 HWPX의 음수 대비와 두 색 그러데이션을 각각 HWP로 저장했다.
        let cases = [
            (
                Fill {
                    fill_type: FillType::Image,
                    image: Some(ImageFill {
                        fill_mode: ImageFillMode::FitToSize,
                        brightness: -15,
                        contrast: 12,
                        effect: 1,
                        bin_data_id: 1,
                    }),
                    alpha: 21,
                    ..Fill::default()
                },
                152,
            ),
            (
                Fill {
                    fill_type: FillType::Gradient,
                    gradient: Some(GradientFill {
                        gradient_type: 1,
                        angle: 31,
                        center_x: 44,
                        center_y: 60,
                        blur: 66,
                        step_center: 39,
                        colors: vec![0x332211, 0x3377aa],
                        positions: Vec::new(),
                    }),
                    alpha: 19,
                    ..Fill::default()
                },
                298,
            ),
        ];
        for (fill, len) in cases {
            let value = Presentation {
                effect: "blindLeft".into(),
                invert_text: true,
                auto_show: true,
                show_time: 45,
                fill,
                ..Presentation::default()
            };
            let raw = value.ctrl_data();
            assert_eq!(raw.len(), len);
            if len == 152 {
                assert_eq!(&raw[82..88], &[0x1e, 0x40, 2, 0x80, 1, 0]);
                assert_eq!(&raw[100..104], &(-15_i32).to_le_bytes());
                assert_eq!(&raw[108..112], &12_i32.to_le_bytes());
            } else {
                assert_eq!(
                    &raw[160..170],
                    &[0x11, 0x22, 0x33, 0, 5, 0, 0xaa, 0x77, 0x33, 0]
                );
            }
            assert_eq!(*Presentation::from_ctrl_data(&raw).unwrap(), value);
            for n in 0..raw.len() {
                assert!(Presentation::from_ctrl_data(&raw[..n]).is_none());
            }
        }
    }

    #[test]
    fn presentation_parameter_set_matches_hancom_fill_and_effect() {
        // 한컴 한글 12.30에서 NewSection, moveRight, 자동 재생 17, 세로 무늬의 HWPX를 HWP로 저장한 결과.
        let raw = [
            0x021bu16, 1, 0, 0x0219, 0x8000, 0x0219, 6, 0, 0x4004, 9, 1, 0, 0x4005, 9, 17, 0,
            0x4003, 5, 1, 0, 0x4002, 5, 0, 0, 0x4000, 9, 16, 0, 0x0266, 0x8000, 0x0266, 8, 0,
            0x4001, 9, 1, 0, 0x4018, 6, 30, 0, 0x4016, 5, 1, 0, 0x4015, 9, 0x7698, 0x54, 0x4014, 9,
            0x3412, 0x56, 0x402f, 6, 1, 0, 0x4031, 6, 0, 0, 0x4030, 6, 0, 0,
        ]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
        let value = Presentation::from_ctrl_data(&raw).unwrap();
        assert_eq!(value.effect, "moveRight");
        assert_eq!(value.show_time, 17);
        assert!(value.auto_show && value.new_section && !value.invert_text);
        assert_eq!(value.fill.alpha, 30);
        assert_eq!(
            value.fill.solid.unwrap(),
            SolidFill {
                background_color: 0x563412,
                pattern_color: 0x547698,
                pattern_type: 1
            }
        );
        assert_eq!(value.ctrl_data(), raw);
        for n in 0..raw.len() {
            assert!(Presentation::from_ctrl_data(&raw[..n]).is_none());
        }
    }
}
