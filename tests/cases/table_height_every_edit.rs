//! 칸 내용의 높이를 바꾸는 편집은 종류와 관계없이 그 자리에서 바깥 표 높이까지 정한다. 편집 바로 뒤의 행은 글자를
//! 하나 쳤다 지운 뒤의 행과 같다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::MASTER_PAGE_ROOT_PARA;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;
use serde_json::Value;

type Path = [(usize, usize, usize)];

/// 2x1 표와 그 둘째 칸에 놓인 1x1 표.
struct Nested {
    doc: HwpDocument,
    para: usize,
    outer: usize,
    inner: usize,
}

type Edit = fn(&mut Nested);

fn at(json: &str, key: &str) -> usize {
    let value: Value = serde_json::from_str(json).unwrap();
    value[key].as_u64().unwrap() as usize
}

fn path_json(path: &Path) -> String {
    let steps: Vec<String> = (path.iter())
        .map(|(control, cell, para)| {
            format!(r#"{{"controlIdx":{control},"cellIdx":{cell},"cellParaIdx":{para}}}"#)
        })
        .collect();
    format!("[{}]", steps.join(","))
}

impl Nested {
    fn new(inline: bool) -> Self {
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document_native().unwrap();
        let made = doc.create_table_native(0, 0, 0, 2, 1).unwrap();
        let (para, outer) = (at(&made, "paraIdx"), at(&made, "controlIdx"));
        doc.create_table_in_cell_by_path_native(
            0,
            para,
            &[(outer, 1, 0)],
            0,
            1,
            1,
            None,
            None,
            inline,
        )
        .unwrap();
        let mut nested = Self {
            doc,
            para,
            outer,
            inner: 0,
        };
        nested.inner = nested.control(|control| matches!(control, Control::Table(_)));
        nested
    }

    /// 둘째 칸 첫 문단에서 `kind`인 컨트롤 자리.
    fn control(&self, kind: fn(&Control) -> bool) -> usize {
        self.outer_table().cells[1].paragraphs[0]
            .controls
            .iter()
            .position(kind)
            .unwrap()
    }

    fn outer_table(&self) -> &rhwp::model::table::Table {
        match &self.doc.document().sections[0].paragraphs[self.para].controls[self.outer] {
            Control::Table(table) => table,
            _ => unreachable!(),
        }
    }

    fn host(&self) -> [(usize, usize, usize); 1] {
        [(self.outer, 1, 0)]
    }

    fn host_json(&self) -> String {
        path_json(&self.host())
    }

    fn inner_path(&self) -> [(usize, usize, usize); 2] {
        [(self.outer, 1, 0), (self.inner, 0, 0)]
    }

    fn inner_cell(&mut self, json: &str) {
        let path = self.inner_path();
        (self
            .doc
            .set_cell_properties_by_cell_path_native(0, self.para, &path, 0, json))
        .unwrap();
    }

    fn inner_table(&mut self, json: &str) {
        let path = self.inner_path();
        (self
            .doc
            .set_table_properties_by_path_native(0, self.para, &path, json))
        .unwrap();
    }

    fn picture(&mut self, json: &str) {
        let index = self.control(|control| matches!(control, Control::Picture(_)));
        let host = self.host_json();
        (self
            .doc
            .set_cell_picture_properties_by_path_native(0, self.para, &host, index, json))
        .unwrap();
    }

    fn insert_picture(&mut self, height: u32) {
        self.insert_picture_at(&self.host(), height);
        self.inner = self.control(|control| matches!(control, Control::Table(_)));
    }

    fn insert_picture_at(&mut self, path: &Path, height: u32) {
        let png = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/issue665/img/second.png");
        let png = std::fs::read(png).unwrap();
        self.doc
            .insert_picture_in_cell_native(
                0, self.para, 0, path, &png, 3000, height, 40, 67, "png", "", None, None,
            )
            .unwrap();
    }

    /// 안쪽 칸에 하나 놓인 그림을 고친다.
    fn inner_picture(&mut self, json: &str) {
        let host = path_json(&self.inner_path());
        (self
            .doc
            .set_cell_picture_properties_by_path_native(0, self.para, &host, 0, json))
        .unwrap();
    }

    /// 바깥 첫 칸에 세 문단을 적는다.
    fn type_three_lines(&mut self) {
        for para in 0..3 {
            let path = [(self.outer, 0, para)];
            self.type_text(&path, "가");
            if para < 2 {
                (self
                    .doc
                    .split_paragraph_in_cell_by_path(0, self.para, &path, 1, None))
                .unwrap();
            }
        }
    }

    fn shape(&mut self, json: &str) {
        let index = self.control(|control| matches!(control, Control::Shape(_)));
        let host = self.host_json();
        (self
            .doc
            .set_cell_shape_properties_by_path_native(0, self.para, &host, index, json))
        .unwrap();
    }

    fn insert_shape(&mut self) {
        let path = self.host();
        self.doc
            .create_shape_control_by_path_native(
                0,
                self.para,
                &path,
                0,
                (4000, 6000),
                (0, 0),
                true,
                "TopAndBottom",
                "rectangle",
                (false, false),
                &[],
                None,
            )
            .unwrap();
        self.inner = self.control(|control| matches!(control, Control::Table(_)));
    }

    fn insert_equation(&mut self, size: u32) {
        let path = self.host();
        (self
            .doc
            .insert_equation_by_path_native(0, self.para, &path, 0, "x over y", size, 0))
        .unwrap();
        self.inner = self.control(|control| matches!(control, Control::Table(_)));
    }

    fn equation(&mut self, json: &str) {
        let index = self.control(|control| matches!(control, Control::Equation(_)));
        let path = self.host();
        (self
            .doc
            .set_equation_properties_by_path_native(0, self.para, &path, index, json))
        .unwrap();
    }

    fn paragraph(&mut self, path: &Path, json: &str) {
        (self
            .doc
            .apply_para_format_in_cell_by_path(0, self.para, path, json))
        .unwrap();
    }

    fn characters(&mut self, path: &Path, json: &str) {
        (self
            .doc
            .apply_char_format_in_cell_by_path(0, self.para, path, 0, 1, json))
        .unwrap();
    }

    fn type_text(&mut self, path: &Path, text: &str) {
        (self
            .doc
            .insert_text_in_cell_by_path(0, self.para, path, 0, text))
        .unwrap();
    }

    /// 안쪽 칸 첫 줄을 글자로 꽉 채운다. 번호가 앞에 붙으면 한 줄 더 생긴다.
    fn fill_inner_line(&mut self) {
        let path = self.inner_path();
        loop {
            self.type_text(&path, "가");
            let Control::Table(inner) =
                &self.outer_table().cells[1].paragraphs[0].controls[self.inner]
            else {
                unreachable!()
            };
            if inner.cells[0].paragraphs[0].line_segs.len() > 1 {
                break;
            }
        }
        (self
            .doc
            .delete_text_in_cell_by_path(0, self.para, &path, 0, 1))
        .unwrap();
    }

    fn number_inner(&mut self) {
        let id = self.doc.ensure_default_numbering();
        let path = self.inner_path();
        self.paragraph(
            &path,
            &format!(r#"{{"headType":"Number","paraLevel":0,"numberingId":{id}}}"#),
        );
    }

    /// 글자를 하나 쳤다 지운다.
    fn touch(&mut self, path: &Path) {
        self.type_text(path, "가");
        (self
            .doc
            .delete_text_in_cell_by_path(0, self.para, path, 0, 1))
        .unwrap();
    }

    /// 바깥 표의 행마다 (위, 높이) px와 바깥, 안쪽 표의 높이(HWPUNIT).
    fn rows(&self) -> (Vec<(f64, f64)>, Vec<u32>) {
        fn walk(node: &RenderNode, out: &mut Vec<(f64, f64)>) {
            if let RenderNodeType::Table(table) = &node.node_type {
                if table.cell_context.is_none() {
                    let cells = node.children.iter();
                    out.extend(
                        cells
                            .filter(|cell| matches!(cell.node_type, RenderNodeType::TableCell(_)))
                            .map(|cell| (cell.bbox.y, cell.bbox.height)),
                    );
                }
                return;
            }
            for child in &node.children {
                walk(child, out);
            }
        }
        let mut out = Vec::new();
        for page in 0..self.doc.page_count() {
            walk(
                &self.doc.build_page_render_tree(page).unwrap().root,
                &mut out,
            );
        }
        let outer = self.outer_table();
        let mut heights = vec![outer.common.height];
        for control in &outer.cells[1].paragraphs[0].controls {
            if let Control::Table(inner) = control {
                heights.push(inner.common.height);
            }
        }
        (out, heights)
    }

    /// 저장했다 다시 연 문서. 불러온 표에서도 같은 규칙이어야 한다.
    fn reopened(self) -> Self {
        let bytes = self.doc.export_hwpx_native().unwrap();
        Self {
            doc: HwpDocument::new(&bytes).unwrap(),
            ..self
        }
    }
}

#[test]
fn every_kind_of_edit_settles_the_outer_table_at_once() {
    const NONE: Edit = |_| {};
    // (편집, 준비, 편집 하나)
    let edits: &[(&str, Edit, Edit)] = &[
        (
            "안쪽 표 바깥 여백 줄이기",
            |t| t.inner_cell(r#"{"height":4000}"#),
            |t| t.inner_table(r#"{"outerLeft":0,"outerRight":0,"outerTop":0,"outerBottom":0}"#),
        ),
        ("안쪽 표 바깥 여백 늘리기", NONE, |t| {
            t.inner_table(r#"{"outerTop":1500,"outerBottom":1500}"#)
        }),
        ("안쪽 칸 높이 늘리기", NONE, |t| {
            t.inner_cell(r#"{"height":6000}"#)
        }),
        (
            "안쪽 칸 높이 줄이기",
            |t| t.inner_cell(r#"{"height":6000}"#),
            |t| t.inner_cell(r#"{"height":2000}"#),
        ),
        ("안쪽 칸 여백 늘리기", NONE, |t| {
            t.inner_cell(r#"{"applyInnerMargin":true,"paddingTop":2000,"paddingBottom":2000}"#)
        }),
        (
            "안쪽 칸 여백 줄이기",
            |t| t.inner_cell(r#"{"applyInnerMargin":true,"paddingTop":2000,"paddingBottom":2000}"#),
            |t| t.inner_cell(r#"{"applyInnerMargin":true,"paddingTop":0,"paddingBottom":0}"#),
        ),
        ("안쪽 표 안 여백 늘리기", NONE, |t| {
            t.inner_table(r#"{"paddingTop":2000,"paddingBottom":2000}"#)
        }),
        (
            "안쪽 표 안 여백 줄이기",
            |t| t.inner_table(r#"{"paddingTop":2000,"paddingBottom":2000}"#),
            |t| t.inner_table(r#"{"paddingTop":0,"paddingBottom":0}"#),
        ),
        ("안쪽 표 셀 간격 늘리기", NONE, |t| {
            t.inner_table(r#"{"cellSpacing":1000}"#)
        }),
        (
            "안쪽 표 셀 간격 줄이기",
            |t| t.inner_table(r#"{"cellSpacing":1000}"#),
            |t| t.inner_table(r#"{"cellSpacing":0}"#),
        ),
        ("안쪽 표 캡션 넣기", NONE, |t| {
            t.inner_table(r#"{"hasCaption":true}"#)
        }),
        (
            "안쪽 표 캡션 지우기",
            |t| t.inner_table(r#"{"hasCaption":true}"#),
            |t| t.inner_table(r#"{"hasCaption":false}"#),
        ),
        (
            "안쪽 칸 세로쓰기",
            |t| t.inner_cell(r#"{"height":6000}"#),
            |t| t.inner_cell(r#"{"textDirection":1}"#),
        ),
        ("안쪽 표 크기 끌기", NONE, |t| {
            let path = t.inner_path();
            let json = r#"[{"cellIdx":0,"heightDelta":2500}]"#;
            (t.doc
                .resize_table_cells_by_cell_path_native(0, t.para, &path, json))
            .unwrap();
        }),
        ("안쪽 표 줄 넣기", NONE, |t| {
            let path = t.inner_path();
            (t.doc
                .insert_table_row_by_path_native(0, t.para, &path, 0, true))
            .unwrap();
        }),
        (
            "안쪽 표 줄 지우기",
            |t| {
                let path = t.inner_path();
                (t.doc
                    .insert_table_row_by_path_native(0, t.para, &path, 0, true))
                .unwrap();
            },
            |t| {
                let path = t.inner_path();
                (t.doc.delete_table_row_by_path_native(0, t.para, &path, 1)).unwrap();
            },
        ),
        (
            "안쪽 표 지우기",
            |t| t.inner_cell(r#"{"height":6000}"#),
            |t| {
                let host = t.host_json();
                (t.doc
                    .delete_cell_table_control_by_path_native(0, t.para, &host, t.inner))
                .unwrap();
            },
        ),
        (
            "안쪽 표 글자처럼 취급 바꾸기",
            |t| t.inner_cell(r#"{"height":4000}"#),
            |t| t.inner_table(r#"{"treatAsChar":true}"#),
        ),
        ("바깥 칸 여백 늘리기", NONE, |t| {
            let json = r#"{"applyInnerMargin":true,"paddingTop":2000,"paddingBottom":2000}"#;
            (t.doc
                .set_cell_properties_native(0, t.para, t.outer, 1, json))
            .unwrap();
        }),
        (
            "바깥 칸 여백 줄이기",
            |t| {
                let json = r#"{"applyInnerMargin":true,"paddingTop":2000,"paddingBottom":2000}"#;
                (t.doc
                    .set_cell_properties_native(0, t.para, t.outer, 1, json))
                .unwrap();
            },
            |t| {
                let json = r#"{"applyInnerMargin":true,"paddingTop":0,"paddingBottom":0}"#;
                (t.doc
                    .set_cell_properties_native(0, t.para, t.outer, 1, json))
                .unwrap();
            },
        ),
        ("바깥 표 안 여백 늘리기", NONE, |t| {
            let json = r#"{"paddingTop":2000,"paddingBottom":2000}"#;
            (t.doc.set_table_properties_native(0, t.para, t.outer, json)).unwrap();
        }),
        (
            "바깥 표 안 여백 줄이기",
            |t| {
                let json = r#"{"paddingTop":2000,"paddingBottom":2000}"#;
                (t.doc.set_table_properties_native(0, t.para, t.outer, json)).unwrap();
            },
            |t| {
                let json = r#"{"paddingTop":0,"paddingBottom":0}"#;
                (t.doc.set_table_properties_native(0, t.para, t.outer, json)).unwrap();
            },
        ),
        ("바깥 표 셀 간격 늘리기", NONE, |t| {
            (t.doc
                .set_table_properties_native(0, t.para, t.outer, r#"{"cellSpacing":1000}"#))
            .unwrap();
        }),
        ("그림 넣기", NONE, |t| t.insert_picture(5000)),
        (
            "그림 키우기",
            |t| t.insert_picture(5000),
            |t| t.picture(r#"{"height":9000}"#),
        ),
        (
            "그림 줄이기",
            |t| t.insert_picture(9000),
            |t| t.picture(r#"{"height":3000}"#),
        ),
        (
            "그림 바깥 여백",
            |t| t.insert_picture(5000),
            |t| t.picture(r#"{"outerMarginTop":1500,"outerMarginBottom":1500}"#),
        ),
        (
            "그림 지우기",
            |t| t.insert_picture(9000),
            |t| {
                let index = t.control(|control| matches!(control, Control::Picture(_)));
                let host = t.host_json();
                (t.doc
                    .delete_cell_picture_control_by_path_native(0, t.para, &host, index))
                .unwrap();
            },
        ),
        ("도형 키우기", Nested::insert_shape, |t| {
            t.shape(r#"{"height":9000}"#)
        }),
        ("도형 줄이기", Nested::insert_shape, |t| {
            t.shape(r#"{"height":2000}"#)
        }),
        ("도형 지우기", Nested::insert_shape, |t| {
            let index = t.control(|control| matches!(control, Control::Shape(_)));
            let host = t.host_json();
            (t.doc
                .delete_cell_shape_control_by_path_native(0, t.para, &host, index))
            .unwrap();
        }),
        (
            "수식 크기",
            |t| t.insert_equation(1000),
            |t| t.equation(r#"{"fontSize":3000}"#),
        ),
        (
            "수식 지우기",
            |t| t.insert_equation(3000),
            |t| {
                let index = t.control(|control| matches!(control, Control::Equation(_)));
                let path = t.host();
                (t.doc
                    .delete_equation_control_by_path_native(0, t.para, &path, index))
                .unwrap();
            },
        ),
        ("안쪽 문단 간격 늘리기", NONE, |t| {
            let path = t.inner_path();
            t.paragraph(&path, r#"{"spacingBefore":4000,"spacingAfter":2000}"#)
        }),
        (
            "안쪽 문단 간격 줄이기",
            |t| {
                let path = t.inner_path();
                t.paragraph(&path, r#"{"spacingBefore":4000,"spacingAfter":2000}"#)
            },
            |t| {
                let path = t.inner_path();
                t.paragraph(&path, r#"{"spacingBefore":0,"spacingAfter":0}"#)
            },
        ),
        (
            "안쪽 문단 번호 매기기",
            Nested::fill_inner_line,
            Nested::number_inner,
        ),
        (
            "안쪽 문단 번호 없애기",
            |t| {
                t.fill_inner_line();
                t.number_inner()
            },
            |t| {
                let path = t.inner_path();
                t.paragraph(&path, r#"{"headType":"None"}"#)
            },
        ),
        ("바깥 문단 간격 늘리기", NONE, |t| {
            let path = t.host();
            t.paragraph(&path, r#"{"spacingBefore":4000}"#)
        }),
        (
            "안쪽 글자 키우기",
            |t| {
                let path = t.inner_path();
                t.type_text(&path, "나")
            },
            |t| {
                let path = t.inner_path();
                t.characters(&path, r#"{"fontSize":4000}"#)
            },
        ),
        (
            "안쪽 글자 줄이기",
            |t| {
                let path = t.inner_path();
                t.type_text(&path, "나");
                t.characters(&path, r#"{"fontSize":4000}"#)
            },
            |t| {
                let path = t.inner_path();
                t.characters(&path, r#"{"fontSize":1000}"#)
            },
        ),
        ("스타일 글자 키우기", NONE, |t| {
            assert!(t.doc.update_style_shapes(0, r#"{"fontSize":4000}"#, "{}"))
        }),
        (
            "묶음 안에서 안쪽 글자를 키우고 번호 글자 바꾸기",
            |t| {
                let path = t.inner_path();
                t.type_text(&path, "나");
                // 번호는 표 밖 문단이 쓴다. 번호 글자를 바꾸면 문서 전체를 다시 조판한다.
                let id = t.doc.ensure_default_numbering();
                let last = t.doc.document().sections[0].paragraphs.len() - 1;
                (t.doc.apply_para_format_native(
                    0,
                    last,
                    &format!(r#"{{"headType":"Number","paraLevel":0,"numberingId":{id}}}"#),
                ))
                .unwrap();
            },
            |t| {
                let id = t.doc.ensure_default_numbering();
                let path = t.inner_path();
                t.doc.begin_batch_native().unwrap();
                t.characters(&path, r#"{"fontSize":4000}"#);
                (t.doc
                    .set_numbering_char_shape_native(id, 0, Some(r#"{"fontSize":1100}"#)))
                .unwrap();
                t.doc.end_batch_native().unwrap();
            },
        ),
        (
            "스타일 문단 간격 줄이기",
            |t| {
                assert!(t
                    .doc
                    .update_style_shapes(0, "{}", r#"{"spacingBefore":4000}"#))
            },
            |t| assert!(t.doc.update_style_shapes(0, "{}", r#"{"spacingBefore":0}"#)),
        ),
    ];
    assert_settled(edits);
}

/// 안쪽 표 칸에 붙인 글과 그 칸의 그림도 편집 하나로 안쪽 표와 바깥 표의 높이를 함께 정한다.
#[test]
fn an_edit_inside_the_inner_cell_settles_both_tables() {
    const PICTURE: Edit = |t| {
        let path = t.inner_path();
        t.insert_picture_at(&path, 5000)
    };
    assert_settled(&[
        ("안쪽 칸에 붙이기", Nested::type_three_lines, |t| {
            let (first, path) = ([(t.outer, 0, 0)], t.inner_path());
            (t.doc
                .copy_selection_in_cell_by_path_native(0, t.para, &first, 0, 0, 2, 1))
            .unwrap();
            (t.doc
                .paste_internal_in_cell_by_path_native(0, t.para, &path, 0))
            .unwrap();
        }),
        (
            "안쪽 칸에 HTML 붙이기",
            |_| {},
            |t| {
                let path = t.inner_path();
                (t.doc.paste_html_in_cell_by_path_native(
                    0,
                    t.para,
                    &path,
                    0,
                    "<p>가</p><p>나</p>",
                ))
                .unwrap();
            },
        ),
        ("안쪽 칸에 그림 넣기", |_| {}, PICTURE),
        ("안쪽 칸 그림 키우기", PICTURE, |t| {
            t.inner_picture(r#"{"height":9000}"#)
        }),
        ("안쪽 칸 그림 바깥 여백", PICTURE, |t| {
            t.inner_picture(r#"{"outerMarginTop":1500,"outerMarginBottom":1500}"#)
        }),
        ("안쪽 칸 그림 돌리기", PICTURE, |t| {
            t.inner_picture(r#"{"rotationAngle":90}"#)
        }),
        (
            "안쪽 글에 스타일 글자 키우기",
            |t| {
                let path = t.inner_path();
                t.type_text(&path, "나")
            },
            |t| assert!(t.doc.update_style_shapes(0, r#"{"fontSize":4000}"#, "{}")),
        ),
    ]);
}

/// 번호 글자 크기를 바꾸면 그 번호를 쓰는 문단의 줄을 다시 나누지 않아, 문단을 고칠 때까지 옛 줄이 남는다.
/// 표 높이와 별개인 줄 나눔 문제이고 본문 문단도 같은 명령을 거친다.
#[test]
#[ignore = "번호 글자 크기를 바꾼 문단의 줄을 다시 나누지 않는다"]
fn a_larger_number_settles_the_outer_table() {
    assert_settled(&[(
        "번호 글자 키우기",
        |t| {
            t.fill_inner_line();
            t.number_inner()
        },
        |t| {
            let id = t.doc.ensure_default_numbering();
            (t.doc
                .set_numbering_char_shape_native(id, 0, Some(r#"{"fontSize":4000}"#)))
            .unwrap();
        },
    )]);
}

/// 편집마다 새 문서와 다시 연 문서, 글자처럼 취급한 안쪽 표와 아닌 표에서 편집 바로 뒤와 글자를 쳤다 지운 뒤를 견준다.
fn assert_settled(edits: &[(&str, Edit, Edit)]) {
    let mut wrong = Vec::new();
    for &(name, prepare, edit) in edits {
        for (inline, loaded) in [(true, false), (false, false), (true, true), (false, true)] {
            let mut nested = Nested::new(inline);
            prepare(&mut nested);
            if loaded {
                nested = nested.reopened();
            }
            edit(&mut nested);
            let settled = nested.rows();
            nested.touch(&[(nested.outer, 0, 0)]);
            if name != "안쪽 표 지우기" {
                let path = nested.inner_path();
                nested.touch(&path);
            }
            let after = nested.rows();
            let same = settled.0.len() == after.0.len()
                && (settled.1.iter().zip(&after.1)).all(|(a, b)| a.abs_diff(*b) <= 10)
                && (settled.0.iter().zip(&after.0))
                    .all(|(a, b)| (a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5);
            if !same {
                wrong.push(format!(
                    "{name} (글자처럼 {inline}, 불러옴 {loaded}): {settled:?} -> {after:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}건\n{}", wrong.len(), wrong.join("\n"));
}

/// 그려진 표마다 높이(px)와, `path`에 놓인 표마다 표 높이(HWPUNIT). 둘 다 바깥 표부터다.
fn table_heights(doc: &HwpDocument, para: usize, path: &Path) -> (Vec<f64>, Vec<u32>) {
    fn walk(node: &RenderNode, out: &mut Vec<f64>) {
        if matches!(node.node_type, RenderNodeType::Table(_)) {
            out.push(node.bbox.height);
        }
        for child in &node.children {
            walk(child, out);
        }
    }
    let mut drawn = Vec::new();
    for page in 0..doc.page_count() {
        walk(&doc.build_page_render_tree(page).unwrap().root, &mut drawn);
    }
    let declared = (1..=path.len())
        .filter_map(|depth| {
            let control = path[depth - 1].0;
            if depth == 1 && para == MASTER_PAGE_ROOT_PARA {
                return None;
            }
            match &paragraph_at(doc, para, &path[..depth - 1]).controls[control] {
                Control::Table(table) => Some(table.common.height),
                _ => None,
            }
        })
        .collect();
    (drawn, declared)
}

/// 경로가 가리키는 문단. 바탕쪽은 첫 마디가 바탕쪽 문단을 고르고, 도형의 65534번 칸은 캡션이다.
fn paragraph_at<'a>(doc: &'a HwpDocument, para: usize, path: &Path) -> &'a Paragraph {
    let section = &doc.document().sections[0];
    let (mut at, path) = if para == MASTER_PAGE_ROOT_PARA {
        let (slot, _, inner) = path[0];
        let master = &section.section_def.master_pages[slot];
        (&master.paragraphs[inner], &path[1..])
    } else {
        (&section.paragraphs[para], path)
    };
    for &(control, cell, inner) in path {
        at = match &at.controls[control] {
            Control::Table(table) => &table.cells[cell].paragraphs[inner],
            Control::Shape(shape) => {
                let drawing = shape.drawing().unwrap();
                if cell == 65534 {
                    &drawing.caption.as_ref().unwrap().paragraphs[inner]
                } else {
                    &drawing.text_box.as_ref().unwrap().paragraphs[inner]
                }
            }
            _ => unreachable!(),
        };
    }
    at
}

/// 본문 밖의 자리. (문서, 뿌리 문단, 표를 넣을 문단까지의 경로)
fn blank_area(area: &str) -> (HwpDocument, usize, Vec<(usize, usize, usize)>) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let shape = |doc: &HwpDocument, para: usize, path: &Path| {
        (paragraph_at(doc, para, path).controls.iter())
            .position(|control| matches!(control, Control::Shape(_)))
            .unwrap()
    };
    if area == "글상자 캡션" {
        let made = (doc.create_shape_control_native(
            0,
            0,
            0,
            20000,
            4000,
            0,
            0,
            false,
            "TopAndBottom",
            "textbox",
            false,
            false,
            &[],
        ))
        .unwrap();
        let (para, control) = (at(&made, "paraIdx"), at(&made, "controlIdx"));
        (doc.set_shape_properties_native(0, para, control, r#"{"hasCaption":true}"#)).unwrap();
        return (doc, para, vec![(control, 65534, 0)]);
    }
    let mut path = vec![(0, 0, 0)];
    (doc.create_master_page_native(0, r#"{"applyTo":0}"#)).unwrap();
    if area == "바탕쪽 글상자" {
        (doc.create_shape_control_by_path_native(
            0,
            MASTER_PAGE_ROOT_PARA,
            &path,
            0,
            (30000, 40000),
            (0, 0),
            false,
            "TopAndBottom",
            "textbox",
            (false, false),
            &[],
            None,
        ))
        .unwrap();
        path.push((shape(&doc, MASTER_PAGE_ROOT_PARA, &path), 0, 0));
    }
    (doc, MASTER_PAGE_ROOT_PARA, path)
}

/// 바탕쪽과 도형 캡션처럼 본문 밖에 둔 겹친 표도 편집한 자리에서 높이가 정해진다. 안쪽 칸을 고친 바로 뒤가 글자를
/// 쳤다 지운 뒤, 저장했다 다시 연 뒤와 같다.
#[test]
fn nested_tables_outside_the_body_settle_at_once() {
    // (편집, 준비할 칸 속성, 고칠 칸 속성, 고칠 글자 속성)
    let edits = [
        ("높이 늘리기", None, Some(r#"{"height":8000}"#), None),
        (
            "높이 줄이기",
            Some(r#"{"height":8000}"#),
            Some(r#"{"height":2000}"#),
            None,
        ),
        (
            "여백 늘리기",
            None,
            Some(r#"{"applyInnerMargin":true,"paddingTop":2000,"paddingBottom":2000}"#),
            None,
        ),
        ("세로쓰기", None, Some(r#"{"textDirection":1}"#), None),
        ("글자 키우기", None, None, Some(r#"{"fontSize":4000}"#)),
    ];
    let mut wrong = Vec::new();
    for area in ["바탕쪽", "바탕쪽 글상자", "글상자 캡션"] {
        for (edit, prepare, cell, text) in edits {
            for (loaded, batch) in [(false, false), (false, true), (true, false), (true, true)] {
                let (mut doc, para, mut path) = blank_area(area);
                // 두 줄 표의 둘째 칸에 한 칸 표를 넣는다.
                for (rows, cell) in [(2, 1), (1, 0)] {
                    doc.create_table_in_cell_by_path_native(
                        0, para, &path, 0, rows, 1, None, None, true,
                    )
                    .unwrap();
                    let control = (paragraph_at(&doc, para, &path).controls.iter())
                        .position(|control| matches!(control, Control::Table(_)))
                        .unwrap();
                    path.push((control, cell, 0));
                }
                (doc.insert_text_in_cell_by_path(0, para, &path, 0, "가나다라")).unwrap();
                if let Some(json) = prepare {
                    doc.set_cell_properties_by_cell_path_native(0, para, &path, 0, json)
                        .unwrap();
                }
                if loaded {
                    doc = HwpDocument::new(&doc.export_hwpx_native().unwrap()).unwrap();
                }
                if batch {
                    doc.begin_batch_native().unwrap();
                }
                if let Some(json) = cell {
                    doc.set_cell_properties_by_cell_path_native(0, para, &path, 0, json)
                        .unwrap();
                }
                if let Some(json) = text {
                    doc.apply_char_format_in_cell_by_path(0, para, &path, 0, 4, json)
                        .unwrap();
                }
                if batch {
                    doc.end_batch_native().unwrap();
                }
                let name = format!("{area}, {edit}, 불러옴 {loaded}, 묶음 {batch}");
                let settled = table_heights(&doc, para, &path);
                let mut check = |after: &str, other: &(Vec<f64>, Vec<u32>)| {
                    let same = settled.0.len() >= 2
                        && settled.0.len() == other.0.len()
                        && (settled.0.iter().zip(&other.0)).all(|(a, b)| (a - b).abs() < 0.5);
                    if !same {
                        wrong.push(format!("{name}, {after}: {settled:?} -> {other:?}"));
                    }
                };
                for (kind, bytes) in [
                    ("hwp", doc.export_hwp_native().unwrap()),
                    ("hwpx", doc.export_hwpx_native().unwrap()),
                ] {
                    let again = HwpDocument::new(&bytes).unwrap();
                    check(kind, &table_heights(&again, para, &path));
                }
                (doc.insert_text_in_cell_by_path(0, para, &path, 0, "가")).unwrap();
                (doc.delete_text_in_cell_by_path(0, para, &path, 0, 1)).unwrap();
                check("쳤다 지움", &table_heights(&doc, para, &path));
            }
        }
    }
    assert!(wrong.is_empty(), "{}건\n{}", wrong.len(), wrong.join("\n"));
}

/// 세 겹 표에서 가장 안쪽 칸 높이를 바꾸면 바깥 두 표도 그 자리에서 따라가고, 저장했다 다시 열어도 그대로다.
#[test]
fn a_cell_height_settles_every_table_around_it() {
    let close = |a: &[f64], b: &[f64]| {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.5)
    };
    let mut wrong = Vec::new();
    for inline in [true, false] {
        for loaded in [false, true] {
            for batch in [false, true] {
                let mut nested = Nested::new(inline);
                let (para, middle) = (nested.para, nested.inner_path());
                (nested.doc)
                    .create_table_in_cell_by_path_native(
                        0, para, &middle, 0, 1, 1, None, None, inline,
                    )
                    .unwrap();
                let Control::Table(table) =
                    &nested.outer_table().cells[1].paragraphs[0].controls[nested.inner]
                else {
                    unreachable!()
                };
                let deepest = (table.cells[0].paragraphs[0].controls.iter())
                    .position(|control| matches!(control, Control::Table(_)))
                    .unwrap();
                let path = [middle[0], middle[1], (deepest, 0, 0)];
                let mut last: Option<Vec<f64>> = None;
                // 늘린 높이와 줄인 높이의 차이가 세 표에 똑같이 나타나야 한다.
                for height in [8000, 2000, 6000] {
                    if loaded {
                        nested = nested.reopened();
                    }
                    if batch {
                        nested.doc.begin_batch_native().unwrap();
                    }
                    (nested.doc)
                        .set_cell_properties_by_cell_path_native(
                            0,
                            para,
                            &path,
                            0,
                            &format!(r#"{{"height":{height}}}"#),
                        )
                        .unwrap();
                    if batch {
                        nested.doc.end_batch_native().unwrap();
                    }
                    let name =
                        format!("글자처럼 {inline}, 불러옴 {loaded}, 묶음 {batch}, {height}");
                    let (drawn, declared) = table_heights(&nested.doc, para, &path);
                    let grown: Vec<f64> = (last.iter().flatten().zip(&drawn))
                        .map(|(before, now)| now - before)
                        .collect();
                    if drawn.len() != 3 || grown.iter().any(|by| (by - grown[2]).abs() > 0.5) {
                        wrong.push(format!("{name}: {last:?} -> {drawn:?} {declared:?}"));
                    }
                    for (kind, bytes) in [
                        ("hwp", nested.doc.export_hwp_native().unwrap()),
                        ("hwpx", nested.doc.export_hwpx_native().unwrap()),
                    ] {
                        let again = HwpDocument::new(&bytes).unwrap();
                        let again = table_heights(&again, para, &path);
                        if !close(&drawn, &again.0) {
                            wrong.push(format!("{name}, {kind}: {drawn:?} -> {again:?}"));
                        }
                    }
                    last = Some(drawn);
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}건\n{}", wrong.len(), wrong.join("\n"));
}
