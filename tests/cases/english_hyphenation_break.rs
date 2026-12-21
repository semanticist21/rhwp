//! 영어 하이픈 줄 나눔(값 1)의 음절 자리 계약. 한컴 12.30 Mac처럼 소문자 낱말을 음절에서
//! 나누고 줄 끝에 하이픈을 그리며, 한컴이 저장한 auto-hyphenation 줄(bit 19)도 그린다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::paragraph::LineSeg;
use rhwp::wasm_api::HwpDocument;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};

fn value(json: &str) -> Value {
    serde_json::from_str(json).unwrap()
}

// Courier New 15pt는 글자·공백 모두 12px이므로 줄 경계를 글자 수로 계산한다.
fn fixture(text: &str, chars_per_line: u32, unit: u8) -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.set_page_def_native(
        0,
        &json!({"width":chars_per_line*12*75+1500,"height":30000,
            "marginLeft":750,"marginRight":750,"marginTop":750,"marginBottom":750,
            "marginHeader":0,"marginFooter":0,"marginGutter":0})
        .to_string(),
    )
    .unwrap();
    doc.insert_text_native(0, 0, 0, text).unwrap();
    let id = doc.find_or_create_font_id_native("Courier New");
    doc.apply_char_format_native(
        0,
        0,
        0,
        text.chars().count(),
        &json!({"fontId":id,"fontSize":1500,"useFontSpace":true}).to_string(),
    )
    .unwrap();
    doc.apply_para_format_native(
        0,
        0,
        &json!({"alignment":"left","marginLeft":0,"marginRight":0,"indent":0,
            "englishBreakUnit":unit})
        .to_string(),
    )
    .unwrap();
    doc
}

/// 줄마다 (첫 글자 번호, 그린 문자열). 그린 문자열은 표시 문자열이 있으면 그것을 쓴다.
fn rows(doc: &HwpDocument) -> Vec<(u64, String)> {
    let layout = value(&doc.get_page_text_layout_native(0).unwrap());
    let mut lines: BTreeMap<i64, Vec<(u64, String)>> = BTreeMap::new();
    for run in layout["runs"].as_array().unwrap() {
        if run.get("cellIdx").is_some() || run["paraIdx"] != 0 {
            continue;
        }
        let Some(start) = run["charStart"].as_u64() else {
            continue;
        };
        let shown = run
            .get("displayText")
            .unwrap_or(&run["text"])
            .as_str()
            .unwrap()
            .to_owned();
        let y = (run["y"].as_f64().unwrap() * 10.0).round() as i64;
        lines.entry(y).or_default().push((start, shown));
    }
    lines
        .into_values()
        .map(|mut runs| {
            runs.sort_by_key(|(start, _)| *start);
            let first = runs[0].0;
            let text: String = runs.into_iter().map(|(_, text)| text).collect();
            (first, text.trim_end().to_owned())
        })
        .collect()
}

fn reopen(doc: &HwpDocument, hwpx: bool) -> HwpDocument {
    let bytes = if hwpx {
        doc.export_hwpx_native().unwrap()
    } else {
        doc.export_hwp_native().unwrap()
    };
    HwpDocument::from_bytes(&bytes).unwrap()
}

fn line_text(rows: &[(u64, String)]) -> Vec<&str> {
    rows.iter().map(|(_, text)| text.as_str()).collect()
}

#[test]
fn hyphen_mode_breaks_lowercase_words_at_syllables_and_draws_the_hyphen() {
    // 줄에 23글자: "aaaa " 뒤 18글자 안에 `internationaliza-`(17)까지 든다.
    let text = "aaaa internationalization end";
    let mut doc = fixture(text, 23, 0);
    assert_eq!(
        line_text(&rows(&doc)),
        ["aaaa", "internationalization", "end"]
    );
    let word = doc.save_snapshot_native();
    doc.apply_para_format_native(0, 0, r#"{"englishBreakUnit":1}"#)
        .unwrap();
    let hyphenated = rows(&doc);
    assert_eq!(
        line_text(&hyphenated),
        ["aaaa internationaliza-", "tion end"]
    );
    assert_eq!(hyphenated[1].0, 21, "하이픈은 원문 글자가 아니다");
    assert_eq!(doc.document().sections[0].paragraphs[0].text, text);
    // 캐럿은 원문 글자만 센다: 줄 끝 `a` 뒤와 다음 줄 `t` 앞은 서로 다른 줄이다.
    let end = value(&doc.get_cursor_rect_native(0, 0, 20).unwrap());
    let next = value(&doc.get_cursor_rect_native(0, 0, 22).unwrap());
    assert!(next["y"].as_f64().unwrap() > end["y"].as_f64().unwrap());
    for hwpx in [false, true] {
        let saved = reopen(&doc, hwpx);
        assert_eq!(rows(&saved), hyphenated, "hwpx={hwpx}");
        assert_eq!(
            value(&saved.get_para_properties_at_native(0, 0).unwrap())["englishBreakUnit"],
            1
        );
    }
    let applied = doc.save_snapshot_native();
    doc.restore_snapshot_native(word).unwrap();
    assert_eq!(
        line_text(&rows(&doc)),
        ["aaaa", "internationalization", "end"]
    );
    doc.restore_snapshot_native(applied).unwrap();
    assert_eq!(rows(&doc), hyphenated);

    // 한컴에서 nation은 한 덩어리로 넘기고 국제화의 i 뒤도 나눈다.
    for (width, first) in [(15, "aaaa inter-"), (20, "aaaa internationali-")] {
        let doc = fixture(text, width, 1);
        assert_eq!(rows(&doc)[0].1, first);
        for hwpx in [false, true] {
            assert_eq!(rows(&reopen(&doc, hwpx)), rows(&doc));
        }
    }
    let doc = fixture(text, 18, 1);
    assert_eq!(
        line_text(&rows(&doc)),
        ["aaaa internation-", "alization end"]
    );
}

#[test]
fn hyphen_mode_keeps_words_hancom_does_not_hyphenate() {
    // 한컴 12.30 Mac: 대문자로 시작·전부 대문자·여는 괄호 뒤·마침표가 붙은 낱말은 통째로 넘긴다.
    for word in [
        "Internationalization",
        "INTERNATIONALIZATION",
        "(internationalization",
        "internationalization.",
    ] {
        let doc = fixture(&format!("aaaa {word} end"), 23, 1);
        assert_eq!(rows(&doc)[1].1.split(' ').next().unwrap(), word);
    }
    // 45바이트보다 긴 소문자 낱말도 음절 판정을 거친다(줄보다 길면 글자 단위로 넘긴다).
    let long = "a".repeat(60);
    let doc = fixture(&format!("aaaa {long} end"), 23, 1);
    assert_eq!(rows(&doc)[0].1, "aaaa");
    // 쉼표가 붙은 낱말은 나눈다.
    let doc = fixture("aaaa internationalization, end", 23, 1);
    assert_eq!(
        line_text(&rows(&doc)),
        ["aaaa internationaliza-", "tion, end"]
    );
}

/// HWPX의 문단 머리 설정을 바꾸고 첫 문단에 저장 줄(`segs`)을 넣은 사본. `set_bit`이면 첫 줄에
/// 한컴 auto-hyphenation 비트(bit 19)를 세운다. 우리 HWPX 저장본은 새로 짠 줄을 생략한다.
fn patch_hwpx(bytes: &[u8], break_latin: &str, segs: &[LineSeg], set_bit: bool) -> Vec<u8> {
    let lines: String = segs
        .iter()
        .enumerate()
        .map(|(index, seg)| {
            let flags = seg.tag | if set_bit && index == 0 { 1 << 19 } else { 0 };
            format!(
                "<hp:lineseg textpos=\"{}\" vertpos=\"{}\" vertsize=\"{}\" textheight=\"{}\" \
                 baseline=\"{}\" spacing=\"{}\" horzpos=\"{}\" horzsize=\"{}\" flags=\"{}\"/>",
                seg.text_start,
                seg.vertical_pos,
                seg.line_height,
                seg.text_height,
                seg.baseline_distance,
                seg.line_spacing,
                seg.column_start,
                seg.segment_width,
                flags
            )
        })
        .collect();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        let name = file.name().unwrap().to_string();
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        if name == "Contents/header.xml" {
            data = String::from_utf8(data)
                .unwrap()
                .replace(
                    "breakLatinWord=\"HYPHENATION\"",
                    &format!("breakLatinWord=\"{break_latin}\""),
                )
                .into_bytes();
        }
        if name == "Contents/section0.xml" {
            let xml = String::from_utf8(data).unwrap();
            assert!(!xml.contains("<hp:linesegarray>"), "저장 줄이 이미 있다");
            let end = xml.find("</hp:p>").expect("첫 문단");
            data = format!(
                "{}<hp:linesegarray>{lines}</hp:linesegarray>{}",
                &xml[..end],
                &xml[end..]
            )
            .into_bytes();
        }
        let options =
            zip::write::SimpleFileOptions::default().compression_method(file.compression());
        out.start_file(name, options).unwrap();
        out.write_all(&data).unwrap();
    }
    out.finish().unwrap().into_inner()
}

#[test]
fn stored_auto_hyphenation_rows_draw_the_hyphen_hancom_saved() {
    let doc = fixture("aaaa internationalization end", 23, 1);
    // HWP 저장본은 줄을 남기므로 그 저장 줄(`internationaliza|tion`)을 HWPX에 옮긴다.
    let segs = reopen(&doc, false).document().sections[0].paragraphs[0]
        .line_segs
        .clone();
    assert_eq!(segs.len(), 2);
    let bytes = doc.export_hwpx_native().unwrap();
    // 한컴 저장본처럼 bit 19가 선 저장 줄은 문단 값과 상관없이 그 경계에 하이픈을 그린다.
    let marked = HwpDocument::from_bytes(&patch_hwpx(&bytes, "KEEP_WORD", &segs, true)).unwrap();
    assert_eq!(
        value(&marked.get_para_properties_at_native(0, 0).unwrap())["englishBreakUnit"],
        0
    );
    assert_eq!(
        line_text(&rows(&marked)),
        ["aaaa internationaliza-", "tion end"]
    );
    let unmarked = HwpDocument::from_bytes(&patch_hwpx(&bytes, "KEEP_WORD", &segs, false)).unwrap();
    let rows = rows(&unmarked);
    assert!(
        rows.iter().all(|(_, text)| !text.ends_with('-')),
        "{rows:?}"
    );
}

#[test]
fn prefixed_nouns_keep_the_ending_together_at_a_line_break() {
    // 한컴 12.30에서 Courier New 15pt로 저장한 첫 줄 끝(자동 하이픈 비트가 선 줄).
    for (word, left) in [
        ("implementation", "im"),
        ("implementations", "im"),
        ("imagination", "imagi"),
        ("immigration", "immigra"),
        ("instrumentation", "in"),
        ("integration", "in"),
        ("intercommunication", "inter"),
        ("intercontradiction", "intercon"),
        ("intersubstitutions", "intersub"),
        ("interdetermination", "interdetermina"),
        ("internation", "interna"),
        ("infiltration", "infiltra"),
        ("investigation", "inves"),
        ("initialization", "initializa"),
        ("internalization", "internal"),
        ("industrialization", "industrializa"),
        ("presentation", "pre"),
        ("presentations", "pre"),
        ("prediction", "pre"),
        ("precisions", "pre"),
        ("preparation", "prepara"),
        ("preservation", "preserva"),
        ("predisposition", "predis"),
        ("expression", "ex"),
        ("explanations", "ex"),
        ("expectation", "expect"),
        ("examination", "examina"),
        ("exploration", "explora"),
        ("information", "in"),
        ("interactions", "inter"),
        ("discussion", "dis"),
        ("transportation", "trans"),
        ("transition", "tran"),
        ("transmissions", "trans"),
        ("nonparticipation", "non"),
        ("supervision", "super"),
        ("hyperinflation", "hyper"),
        ("miscommunication", "mis"),
        ("misinterpretations", "misinter"),
        ("substitution", "sub"),
        ("subscriptions", "sub"),
        ("concentration", "concen"),
        ("contradiction", "contra"),
        ("contraction", "con"),
        ("discrimination", "discrim"),
        ("disintegration", "disintegra"),
        ("consideration", "consid"),
        ("inspiration", "inspira"),
        ("education", "educa"),
    ] {
        let text = format!("aaaa {word} end");
        let doc = fixture(&text, 4 + word.len() as u32, 1);
        let lines = rows(&doc);
        assert_eq!(lines[0].1, format!("aaaa {left}-"), "{word}");
        assert_eq!(lines[1].0, (5 + left.len()) as u64);
        assert_eq!(doc.document().sections[0].paragraphs[0].text, text);
        for hwpx in [false, true] {
            assert_eq!(rows(&reopen(&doc, hwpx)), lines, "{word} hwpx={hwpx}");
        }
    }
}

#[test]
fn compound_prefixes_keep_the_rest_of_the_word_together() {
    // 한컴 12.30에서 줄의 남은 너비를 한 글자씩 늘려 확인한 접두사와 접미사 경계.
    for (word, available, left) in [
        ("organization", 5, "or"),
        ("organization", 6, "organ"),
        ("organisations", 10, "organ"),
        ("organizing", 9, "organiz"),
        ("organized", 8, "or"),
        ("organised", 8, "organ"),
        ("reorganization", 10, "re"),
        ("reorganisation", 11, "reorganisa"),
        ("reorganized", 9, "reor"),
        ("reorganised", 9, "reorgan"),
        ("reorganizing", 9, "reorgan"),
        ("reorganising", 9, "re"),
        ("unorganized", 10, "un"),
        ("misorganisations", 11, "misorgani"),
        ("misorganizing", 10, "misorgan"),
        ("misorganising", 10, "misorga"),
        ("autoorganises", 10, "autoorga"),
        ("deorganised", 10, "deorgan"),
        ("disorganizing", 11, "disorganiz"),
        ("interorganisational", 12, "inter"),
        ("interorganizationally", 18, "interorganization"),
        ("organizationally", 10, "organiza"),
        ("organizationally", 14, "organization"),
        ("underestimate", 11, "under"),
        ("underscored", 10, "un"),
        ("underselling", 11, "undersell"),
        ("misunderstand", 7, "mis"),
        ("misunderstanding", 12, "mis"),
        ("misunderstandings", 15, "misunderstand"),
        ("anticipated", 9, "antici"),
        ("anticipating", 10, "anticipat"),
        ("anticivic", 7, "an"),
        ("antithesis", 9, "antith"),
        ("antitheses", 7, "antith"),
        ("hypothesis", 9, "hypoth"),
        ("hypotheses", 8, "hypoth"),
        ("parentheses", 9, "paren"),
        ("synthesis", 8, "syn"),
        ("supervision", 5, "su"),
        ("hyperinflation", 5, "hy"),
        ("disintegration", 10, "dis"),
        ("suborganization", 11, "sub"),
        ("suborganization", 12, "suborganiza"),
        ("resynthesis", 10, "resyn"),
        ("counterhypothesis", 15, "counterhypo"),
        ("counterhypotheses", 15, "counter"),
        ("biosynthesis", 10, "biosyn"),
        ("biosyntheses", 10, "bio"),
        ("impressive", 9, "im"),
        ("imaginative", 10, "imagi"),
        ("insistence", 9, "insist"),
        ("independent", 10, "in"),
        ("independently", 12, "in"),
        ("dependent", 8, "depend"),
        ("dependencies", 11, "depend"),
        ("interdependent", 13, "inter"),
        ("interdependence", 14, "inter"),
        ("interdependences", 14, "interdepend"),
        ("inconsistent", 11, "incon"),
        ("inconvenient", 10, "incon"),
        ("inadvertent", 10, "in"),
        ("insistent", 8, "insist"),
        ("inclement", 8, "in"),
        ("investment", 9, "invest"),
        ("internment", 6, "in"),
        ("undependableness", 13, "undepend"),
        ("influence", 8, "influ"),
        ("interference", 11, "interfer"),
        ("hyperactive", 10, "hyper"),
        ("superabundance", 11, "super"),
        ("underperformance", 14, "under"),
        ("postoperative", 11, "post"),
        ("table", 4, "ta"),
        ("page", 3, ""),
        ("pages", 4, "pa"),
        ("header", 5, "head"),
        ("footer", 5, "foot"),
        ("editing", 4, "ed"),
        ("articles", 6, "ar"),
        ("recommendations", 12, "recom"),
        ("document", 4, ""),
        ("document", 5, "docu"),
        ("documents", 4, ""),
        ("documentation", 11, "doc"),
        ("documentary", 9, "docu"),
        ("documentaries", 6, "doc"),
        ("documentaries", 9, "documen"),
        ("computers", 8, "com"),
        ("computerized", 10, "compu"),
        ("computerization", 12, "computer"),
        ("computerizing", 11, "computeriz"),
        ("representative", 10, "repre"),
        ("hyphenating", 10, "hyphen"),
        ("photographs", 10, "photo"),
        ("photography", 10, "photog"),
        ("photographer", 10, "photogra"),
        ("photographically", 14, "photo"),
        ("photocopying", 11, "photo"),
        ("photoelectric", 11, "photo"),
        ("phototelegraphic", 8, "photo"),
        ("phototelegraphic", 11, "phototele"),
        ("photosynthetically", 12, "photo"),
        ("photosynthetically", 14, "photosyntheti"),
        ("aerophotography", 8, "aero"),
        ("aerophotography", 12, "aerophotog"),
        ("aerophotographs", 11, "aerophoto"),
        ("aerodynamics", 10, "aerody"),
        ("aerospace", 4, ""),
        ("aeronautics", 4, "aer"),
        ("aeronautics", 9, "aero"),
        ("aeroengine", 8, "aero"),
        ("aeroengines", 8, "aeroen"),
        ("aerobic", 4, ""),
        ("aerobically", 6, "aerob"),
        ("anaerobic", 6, "anae"),
        ("anaerobically", 6, "anae"),
        ("aerobiologist", 11, "aerobiolo"),
        ("formation", 8, "for"),
        ("formations", 9, "for"),
        ("formative", 8, "for"),
        ("formatted", 8, "for"),
        ("formatting", 8, "format"),
        ("unformatted", 10, "un"),
        ("reformatting", 7, "re"),
        ("reformatting", 10, "reformat"),
        ("deformation", 6, "de"),
        ("deformation", 10, "deforma"),
        ("reformation", 4, "ref"),
        ("reformation", 8, "reforma"),
        ("reformationist", 13, "reformation"),
        ("informational", 6, "in"),
        ("bioinformatics", 12, "bio"),
        ("performative", 11, "perform"),
        ("preformationism", 13, "preformation"),
        ("deformity", 8, "de"),
        ("deformities", 10, "deform"),
        ("formational", 10, "forma"),
        ("formationals", 11, "forma"),
        ("preformatting", 8, "pre"),
        ("reformattable", 7, "re"),
        ("telecommunications", 4, "tel"),
        ("telecommunications", 16, "tele"),
        ("communication", 10, "communica"),
        ("infrastructure", 13, "infra"),
        ("necessitates", 11, "neces"),
        ("necessitating", 8, "neces"),
        ("necessitating", 12, "necessitat"),
        ("comprehensive", 12, "compre"),
        ("comprehension", 12, "compre"),
        ("incomprehensible", 14, "in"),
        ("standardization", 13, "stand"),
        ("standardisation", 13, "stand"),
        ("standardizing", 6, "stand"),
        ("standardizing", 12, "standardiz"),
        ("standardising", 12, "stand"),
        ("testable", 7, "test"),
        ("testability", 5, "tes"),
        ("testabilities", 12, "testabil"),
        ("tested", 5, "test"),
        ("environmental", 12, "environ"),
        ("environmentally", 14, "environ"),
        ("departmental", 11, "de"),
        ("departmentalized", 15, "de"),
        ("departmentalize", 14, "departmen"),
        ("departmentalizes", 15, "departmental"),
        ("departmentalization", 18, "departmentaliza"),
        ("interdepartmental", 16, "inter"),
        ("professional", 11, "pro"),
        ("professionally", 13, "pro"),
        ("professionalizes", 15, "pro"),
        ("unprofessional", 13, "unprofes"),
        ("services", 7, "serv"),
        ("customers", 8, "custom"),
        ("material", 6, "mate"),
        ("material", 7, "materi"),
        ("accessible", 9, "acces"),
        ("operations", 9, "oper"),
        ("operational", 10, "opera"),
        ("operationally", 12, "operation"),
        ("productivity", 11, "pro"),
        ("productivities", 13, "productiv"),
        ("security", 7, "se"),
        ("securities", 9, "secur"),
        ("regulation", 9, "regu"),
        ("legislative", 10, "legis"),
        ("servicing", 8, "servic"),
        ("professionalize", 14, "profession"),
        ("acquisition", 10, "acquis"),
        ("regulation", 4, "reg"),
        ("productive", 9, "pro"),
        ("publication", 10, "pub"),
        ("sustainability", 7, "sus"),
        ("sustainability", 13, "sustain"),
        ("solution", 7, "sol"),
        ("regional", 7, "region"),
        ("community", 8, "commun"),
        ("communities", 10, "commun"),
        ("communicative", 9, "communi"),
        ("communicable", 11, "communi"),
        ("commonality", 10, "common"),
        ("economy", 5, "econ"),
        ("economy", 6, "econo"),
        ("economies", 5, ""),
        ("economies", 8, "econo"),
        ("economic", 7, "econom"),
        ("economically", 11, "econom"),
        ("ecoeconomics", 11, "ecoeco"),
        ("economise", 8, "econo"),
        ("economising", 9, "economis"),
        ("economicism", 10, "economic"),
        ("econometrics", 11, "econo"),
        ("socioeconomic", 12, "socio"),
        ("uneconomical", 11, "un"),
        ("noneconomic", 10, "non"),
        ("educated", 3, ""),
        ("academic", 7, "academ"),
        ("academics", 8, "academ"),
        ("academically", 11, "academ"),
        ("academician", 7, "acad"),
        ("industry", 7, "in"),
        ("industries", 9, "in"),
        ("industrialize", 12, "industri"),
        ("industrializes", 12, "in"),
        ("industrializing", 13, "industrializ"),
        ("deindustrialization", 12, "dein"),
        ("reindustrialization", 12, "re"),
        ("individual", 9, "in"),
        ("individualize", 11, "individu"),
        ("individualizes", 11, "in"),
        ("individualities", 13, "in"),
        ("university", 9, "uni"),
        ("universities", 11, "uni"),
        ("universalized", 12, "uni"),
        ("universalistic", 13, "universal"),
        ("universalization", 15, "universal"),
        ("internal", 7, "in"),
        ("external", 7, "ex"),
        ("internalized", 11, "in"),
        ("internalizing", 10, "internal"),
        ("interior", 7, "in"),
        ("interiorization", 11, "interior"),
        ("externalisation", 12, "external"),
        ("intermediate", 11, "inter"),
        ("intermediaries", 12, "inter"),
        ("interdisciplinary", 12, "inter"),
        ("interviewees", 10, "inter"),
        ("interplanetary", 13, "interplan"),
        ("internationals", 13, "interna"),
        ("internationalism", 15, "inter"),
        ("internationalized", 13, "internation"),
        ("internationalised", 13, "inter"),
        ("internationalised", 15, "international"),
        ("nationalities", 12, "nation"),
        ("nationalisms", 11, "national"),
        ("photosynthesis", 13, "photosyn"),
        ("antifascist", 10, "anti"),
        ("antiabolitionist", 12, "anti"),
        ("antisuffragist", 12, "antisuffra"),
        ("antitheist", 8, "antithe"),
        ("antireflective", 12, "antire"),
        ("noninterference", 12, "non"),
        ("subconference", 9, "subcon"),
        ("convenience", 10, "con"),
        ("conference", 9, "confer"),
        ("inconvenience", 11, "incon"),
        ("unimpressive", 10, "unim"),
        ("inexperience", 11, "inex"),
        ("understanding", 12, "under"),
        ("underachieving", 12, "underachiev"),
        ("underdevelopment", 14, "under"),
        ("outstanding", 10, "out"),
        ("outgoing", 7, "out"),
        ("outinvestment", 11, "outinvest"),
        ("anti", 3, "an"),
        ("responsibility", 12, "responsi"),
        ("responsibilities", 14, "re"),
        ("possibilities", 10, "possibil"),
        ("accessibility", 6, "acces"),
        ("accessibilities", 6, "ac"),
        ("accessibilities", 11, "accessibil"),
        ("incompatibility", 12, "in"),
        ("incontrovertibility", 13, "incon"),
        ("unintelligibility", 13, "unin"),
        ("incomprehensibilities", 16, "in"),
        ("perceptibility", 8, "percept"),
        ("perceptibilities", 8, "percep"),
        ("flexibilities", 10, "flex"),
        ("flexibility", 9, "flexi"),
        ("impossibilities", 12, "im"),
        ("irreversibility", 12, "irrever"),
        ("transmissibilities", 14, "trans"),
        ("extraordinary", 5, "ex"),
        ("extraordinary", 12, "extra"),
        ("extraordinarily", 14, "extra"),
        ("extraordinariness", 14, "extraordinari"),
        ("extraterrestrial", 14, "extra"),
        ("extracellular", 12, "ex"),
        ("extracutaneous", 10, "extracuta"),
        ("extracurricular", 14, "extra"),
        ("extracurricularly", 15, "extra"),
        ("extravagant", 9, "ex"),
        ("extraverting", 11, "extravert"),
        ("extracting", 8, "extract"),
        ("extrapolating", 11, "extrapolat"),
        ("extradition", 10, "extra"),
        ("extraction", 9, "ex"),
        ("extraconstitutionally", 18, "extraconstitution"),
        ("transcontinental", 15, "trans"),
        ("transatlantic", 12, "trans"),
        ("transferring", 11, "trans"),
        ("transconscious", 9, "transcon"),
        ("transitionalness", 13, "transitional"),
        ("transnational", 11, "transna"),
        ("transcriptional", 12, "transcrip"),
        ("transitional", 10, "transi"),
        ("transcendental", 12, "tran"),
        ("transient", 8, "tran"),
        ("transistor", 9, "tran"),
        ("transistors", 10, "tran"),
        ("transit", 6, "trans"),
        ("antifreeze", 9, "anti"),
        ("antivirus", 8, "anti"),
        ("antitrust", 8, "anti"),
        ("antiinflammatory", 14, "antiin"),
        ("antihistamines", 12, "antihist"),
        ("anticommunism", 12, "anticommun"),
        ("antiestablishment", 14, "antiestablish"),
        ("antidisestablishmentarianism", 26, "anti"),
        ("anticipatory", 10, "antici"),
        ("antiquities", 10, "antiqui"),
        ("antics", 5, "an"),
        ("antibiotics", 8, "anti"),
        ("antiseptic", 9, "anti"),
        ("anticorrosion", 11, "anti"),
        ("antisocial", 9, "anti"),
        ("antiviral", 8, "anti"),
        ("antiemetic", 9, "antie"),
        ("antithrombotic", 12, "antith"),
        ("anticapitalism", 12, "anti"),
        ("antidumping", 8, "anti"),
        ("antidumping", 9, "antidump"),
        ("antijamming", 9, "antijam"),
        ("antialiasing", 9, "anti"),
        ("antialiasing", 10, "antialias"),
        ("anticoagulating", 14, "anti"),
        ("antiglobalization", 13, "anti"),
        ("antiglobalization", 14, "antiglobaliza"),
        ("antiinflation", 12, "antiin"),
        ("antiinflationist", 12, "antiin"),
        ("antiaging", 8, "antiag"),
        ("overdo", 5, "over"),
        ("overt", 4, ""),
        ("overestimate", 10, "over"),
        ("overinvestment", 12, "overinvest"),
        ("microprocessor", 4, "mi"),
        ("microprocessor", 11, "micro"),
        ("microbes", 7, "mi"),
        ("microscopically", 14, "microscopi"),
        ("multimedia", 4, "mul"),
        ("multimedia", 9, "multi"),
        ("multinationals", 13, "multina"),
        ("multidimensional", 12, "multidimen"),
        ("counter", 6, "coun"),
        ("countermeasure", 11, "counter"),
        ("counterargument", 12, "counterargu"),
        ("counterrevolutionary", 17, "counterrevolu"),
        ("selfishness", 9, "self"),
        ("overdevelopment", 13, "over"),
        ("multinationally", 10, "multina"),
        ("multinationally", 12, "multination"),
        ("microbenchmark", 11, "microbe"),
        ("Multimedia", 9, ""),
        ("overestimate.", 10, ""),
    ] {
        let text = format!("aaaa {word} end");
        let doc = fixture(&text, 5 + available, 1);
        let lines = rows(&doc);
        let first = if left.is_empty() {
            "aaaa".to_string()
        } else {
            format!("aaaa {left}-")
        };
        assert_eq!(lines[0].1, first, "{word}, {available}");
        assert_eq!(lines[1].0, (5 + left.len()) as u64);
        assert_eq!(doc.document().sections[0].paragraphs[0].text, text);
        for hwpx in [false, true] {
            assert_eq!(
                rows(&reopen(&doc, hwpx)),
                lines,
                "{word}, {available}, hwpx={hwpx}"
            );
        }
    }
}

#[test]
fn narrow_line_draws_only_a_hyphen_that_fits() {
    // 네 칸이면 글자 단위로 끊고, 다섯 칸이면 접두사 뒤 하이픈도 들어간다.
    for (word, width, first) in [
        ("overdo", 4, "over"),
        ("overdo", 5, "over-"),
        ("x-overdo", 6, "x-over"),
        ("x-overdo", 7, "x-over-"),
        ("X-overdo", 6, "X-over"),
        ("X-overdo", 7, "X-over-"),
    ] {
        let doc = fixture(word, width, 1);
        let expected = vec![
            (0, first.to_owned()),
            (word.len() as u64 - 2, "do".to_owned()),
        ];
        assert_eq!(rows(&doc), expected, "width={width}");
        for hwpx in [false, true] {
            let saved = reopen(&doc, hwpx);
            assert_eq!(rows(&saved), expected, "width={width}, hwpx={hwpx}");
        }
    }
}

/// 한컴 12.30 Mac PDF에서 남는 너비를 한 칸씩 바꿔 잰 영어 낱말 727개의 나눔 자리.
const HANCOM_MEASURED_WORDS: &str = "
abil-ity ab-so-lute ab-so-lutely ab-stract aca-dem-ic ac-cept-able ac-ci-dent ac-ci-dental
ac-com-pany ac-cord-ing ac-cord-ingly ac-count-ing ach-ieve-ment ac-knowl-edge ac-tiv-ity
ac-tually ad-di-tion ad-di-tional ad-dress ad-equate ad-just-ment ad-min-istration
ad-min-istrator ad-min-istrators ad-vant-age ad-van-tages ad-ven-ture ad-ver-tis-ing
af-ter-noon agree-ment ag-ri-culture al-lo-ca-tor al-pha-bet al-pha-bet-ical al-pha-nu-meric
al-pha-nu-merics al-ter-native al-ter-natives al-though am-bas-sa-dor amer-i-can anal-y-sis
an-cient an-i-mal an-ni-ver-sary an-no-ta-tion an-nounce-ment any-body apart-ment
ap-pa-rently ap-pear-ance ap-pli-cable ap-pli-ca-tion ap-point-ment ap-pre-ciate
ap-pre-ciates ap-proach ap-pro-priate ap-prox-imately ar-chi-tecture ar-chi-tectures
ar-gu-ment ar-range-ment ar-range-ments as-sess-ment as-sign-able as-sign-ment as-sis-tance
as-so-ci-a-tion as-sump-tion at-mos-phere at-ten-tion at-ti-tude at-trac-tive au-di-ence
au-thenticity au-thor-ity au-to-load-ing au-to-matic avail-able back-ground back-track
bal-loon ba-si-cally bas-ket-ball beau-tiful be-gin-ning be-hav-ior ben-e-fit bi-og-ra-phy
birth-day boun-dary break-fast bril-liant broad-cast broth-er build-ing busi-ness
cal-cu-late cal-cu-lator cal-cu-lators cal-cu-lus cal-en-dar cam-paign can-di-date
ca-pa-bility ca-pacity cap-tiv-ity cas-cade cat-egory cel-e-brate cer-tainly chair-man
chal-lenge cham-pion char-ac-ter chem-ical chil-dren choc-olate cir-cum-stance citi-zen
citi-zens class-room cli-mate co-incidental col-lec-tion col-lege com-bi-na-tion
com-bi-na-tor com-fort-able com-mand com-mer-cial com-mis-sion com-mit-ment com-mit-tee
com-mu-ni-cate com-parable com-par-ison com-pat-i-bility com-pat-ible com-peti-tion
com-piler com-plain com-plete com-plex-ity com-pli-cated com-po-nent com-puter con-cen-trate
con-cerned con-cern-ing con-clusion con-dition con-fer-ence con-fidence con-formance
con-nection con-nectivity con-sequence con-servative con-sid-er con-sid-erable con-sid-ers
con-sistent con-stantly con-struction con-sum-er con-tain-er con-temporary con-tinental
con-tinue con-trary con-tribution con-trib-utor con-trib-utors con-troversial con-vention
con-versation cor-po-ration cor-re-spond coun-se-lor cov-ered cre-a-tivity crea-ture
crim-i-nal criti-cism cul-tural cur-ric-u-lum cus-tom-er dan-ger-ous daugh-ter dead-lock
deal-ing dec-i-mal de-ci-sion de-clared def-i-nitely de-moc-racy dem-on-strate
dem-on-strates de-part-ment de-pres-sion de-scrip-tion des-ig-nator des-ig-nators de-sign-er
des-per-ate de-struc-tion de-tailed de-termine de-termines de-vel-op de-vel-ops de-vi-a-tion
dif-fer-ence dif-fi-cult di-mension di-mensions di-no-saur di-rec-tion di-rec-tor
dis-ability dis-able dis-ables dis-appear dis-appears dis-cipline dis-ciplines dis-cov-ery
dis-crim-ination dis-tribution di-vi-sion do-mes-tic dom-i-nant dra-mat-ic earth-quake
ec-cen-tricity ed-u-ca-tion ef-fec-tive ef-fi-ciency elec-tricity el-e-ment el-e-men-tary
el-e-phant el-i-gi-bility el-i-gi-ble elim-i-nate else-where emer-gency emo-tional
em-ploy-ee em-ploy-ees em-u-lator em-u-lators en-cour-age en-gineer-ing enor-mous
en-ter-tain-ment en-thu-si-asm en-tirely equip-ment es-pe-cially es-tab-lish es-ti-mate
eval-uate eval-uates eval-u-a-tion eve-ning even-tually ev-ery-body evi-dence ex-actly
ex-ami-na-tion ex-am-iner ex-cellent ex-ception ex-cite-ment ex-ec-u-tive ex-ercise
ex-ercises ex-hibition ex-istence ex-pansion ex-pect-ation ex-pensive ex-pe-ri-ence
ex-peri-ment ex-perimental ex-peri-ments ex-planation ex-plora-tion ex-pression ex-tend-ing
ex-tensible ex-tremely fa-cility fa-mil-iar fan-tas-tic fa-vor-ite fa-vor-ites fes-tival
fi-nan-cial fol-low-ing foot-ball for-eign-er for-gotten for-tunately for-ward foun-da-tion
fre-quently friend-ship fright-ened func-tional func-tion-ality fun-da-mental fur-ni-ture
gen-eration gen-erator gen-erators ge-og-raphy gov-ern-ment grad-u-ate grand-mother
grat-i-tude grav-ity great-ly hap-pi-ness har-ness head-quarters heli-copter hi-er-archical
his-tor-ical hor-i-zon-tal hos-pi-tal house-hold hu-man-ity hy-phen-ation hy-poth-esis
hy-po-thetical iden-ti-fication iden-ti-fications il-lus-trate imag-i-nation im-me-di-ately
im-mi-gra-tion im-peccable im-penetrable im-portance im-pos-sible im-pression im-prove-ment
in-activity in-cidental in-compat-ible in-cred-ible in-cre-ment in-cremental in-dependence
in-dication in-dicator in-dicators in-direct in-fallible in-feasible in-finite in-flu-ence
in-gredient in-heritable in-heritance in-i-tiative in-nocent in-sensitivity in-spect
in-spection in-struction in-stru-ment in-strumental in-surance in-telligence in-ter-action
in-ter-activity in-ter-est-ing in-ter-face in-ter-pretation in-ter-view in-troduction
in-ves-tigation in-vest-ment in-visible in-vitation in-volve-ment ir-rel-e-vant
ir-rev-ocable jour-nal-ist judg-ment kitch-en knowl-edge lab-o-ratory land-scape lan-guage
lead-er-ship lec-ture legi-bility leg-is-lation leg-is-lature li-ability lib-eral li-cense
life-style lis-tener lis-ten-ing lit-er-ature lo-ca-tion ma-chi-nery mag-azine mag-azines
main-tenance man-age-ment man-tissa man-u-facture man-u-facturer man-u-facturers
man-u-factures mar-ket-ing mar-riage ma-te-ri-al math-e-mat-ical math-e-matics mean-ingful
meas-ure-ment meas-ure-ments me-chan-ical mech-a-nism med-i-cal med-i-cine mem-ber-ship
me-mo-ri-al men-tioned mes-sage mil-lion-aire min-i-ature min-i-mum min-is-ter mi-nor-ity
mon-itor mon-itors moun-tain move-ment mul-ti-ple mul-ti-plicity mu-nic-i-pal mus-cu-lar
mu-si-cal mu-si-cian mu-ta-bility mys-te-rious nar-ra-tive na-tional na-tively nat-u-rally
nav-i-gable nec-es-sary neg-li-gible ne-go-tia-tion ne-go-tia-tions neigh-bor-hood
nev-er-theless new-comer news-paper night-mare no-body none-the-less north-ern no-ta-bly
noth-ing nu-clear nu-mer-ical ob-jective ob-jectives ob-servation ob-servations ob-viously
oc-ca-sion of-fen-sive of-fi-cially op-er-ation op-er-ator opin-ion op-po-nent op-por-tunity
op-po-si-tion or-di-nary or-gan-ism orig-i-nal oth-er-wise our-selves over-come paint-ing
par-tic-ipant par-tic-ipants par-tic-ular par-tic-ulars part-ner-ship pas-senger
patho-logical pend-ing per-form-ance per-mis-sible per-mis-sion per-pen-dic-u-lar
per-son-ality per-spective per-spectives phe-nom-en-on phi-los-o-phy pho-tog-ra-pher
phys-ical physi-cian plan-ning point-ing po-lit-i-cal pol-lu-tion pop-u-lar pop-u-lar-ity
pop-ulation pop-ulations po-si-tion po-si-tion-al po-si-tion-als pos-si-bility po-ten-tial
prac-tical pref-er-ence pre-fixed preg-nancy prep-a-ra-tion pre-scription pres-i-dential
pres-sure pre-viously prin-ci-pal print-able print-ables pri-or-ity pris-on-er priv-ilege
priv-ileges prob-a-bility prob-ably prob-lem-atic pro-ce-dure pro-ducer pro-duction
pro-fession pro-fessor pro-gram-ming pro-gressive pro-hib-ition pro-mo-tion
pro-nun-ci-a-tion pro-portion pro-portions pro-posal pros-e-cutor pro-tection pro-tections
psy-chol-ogy pub-lication pub-li-city pun-ish-ment qual-ification qual-ifications qual-ity
quar-ter-back query-ing ques-tion ques-tionnaire read-able re-al-ity rea-son-able re-ceipt
rec-og-nition rec-og-nitions rec-om-mend rec-om-mendation re-construction rec-tangular
re-duc-tion ref-er-ence re-flected re-frigerator reg-u-lar reg-u-lation re-la-tion
re-la-tion-ship rel-a-tively rel-a-tivity re-li-ability re-li-gious re-mark-able re-member
re-members re-movable re-peated rep-e-ti-tion rep-re-senta-tive re-pub-lican rep-u-ta-tion
re-quire-ment re-searcher res-i-dent re-sist-ance res-o-lution res-o-lutions res-tau-rant
re-tire-ment re-turned rev-o-lu-tion re-write re-writes round-ing sam-pling sat-isfaction
scan-ning sci-en-tific search-ing sec-re-tary se-lection se-lections sem-i-conductor
sen-sible sen-si-tivity sep-a-ra-ble sep-a-rately sep-a-ra-tor set-tle-ment sig-nature
sig-nificant sim-ilarity sim-u-late sit-uation sit-uations so-cial-ism some-where
so-phis-ti-cated spe-ci-alized spe-cif-i-cally spec-tac-ular spin-ner state-ment
stat-istical strat-egy strength-en strip-ped struc-ture sub-stantial suc-ceed suc-cess-ful
sug-ges-tion su-per-market sup-ple-mental sup-port-er sur-pris-ingly sur-round-ing
sus-cep-tible sym-bolic sym-pathy syn-chro-nous syn-tac-tical tech-nol-ogy tel-e-phone
tel-e-vision tem-per-ature tem-po-rary ter-mi-nator ter-mi-nators ter-ri-ble ter-ri-tory
ter-ror-ism thanks-giv-ing them-selves the-o-ret-ical thou-sand through-out to-morrow
tour-na-ment tra-di-tional trans-formation tran-sitivity trans-portation treat-ment
tre-men-dous tri-an-gu-lar turn-ing typ-i-cal typ-i-cally un-breakable un-certainty
un-changed un-der-go un-der-standing un-employ-ment un-escaped un-filled un-fortunately
uni-verse un-known un-mount un-necessary un-set-ting util-i-ty val-uable veg-e-ta-ble
ve-loc-ity ven-er-able vi-o-la-tion vis-i-bility visi-ble vis-i-tor vo-cabu-lary vol-un-teer
vul-ner-ability vul-ner-able wait-ing won-der-ful work-ing yes-ter-day
";

#[test]
fn measured_words_break_only_where_hancom_breaks_them() {
    let mut wrong = Vec::new();
    for measured in HANCOM_MEASURED_WORDS.split_whitespace() {
        let word = measured.replace('-', "");
        let mut breaks: Vec<usize> = measured
            .match_indices('-')
            .enumerate()
            .map(|(before, (at, _))| at - before)
            .collect();
        breaks.push(word.len() - 1);
        // 다음 자리가 아직 들어가지 않는 너비로 재면 빠진 자리와 더 나눈 자리가 모두 드러난다.
        for (index, available) in breaks.iter().enumerate() {
            let first = match index.checked_sub(1) {
                Some(before) => format!("aaaa {}-", &word[..breaks[before]]),
                None => "aaaa".to_string(),
            };
            let doc = fixture(&format!("aaaa {word} end"), 5 + *available as u32, 1);
            let drawn = rows(&doc)[0].1.clone();
            if drawn != first {
                wrong.push(format!("{measured} {available}: {drawn}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
