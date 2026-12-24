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

/// 같은 방법으로 2026-12-24에 더 잰 2,400개. macOS 설명서(man)에 자주 나오는 여섯 글자 이상 낱말이다.
const HANCOM_MEASURED_MORE: &str = "
aban-don ab-bre-viated ab-bre-vi-a-tion ab-bre-vi-a-tions ab-nor-mal abort-ed aborts ab-sence
ab-sent ab-straction ac-cents ac-cept ac-cepted ac-cept-ing ac-cepts ac-cess ac-cessed ac-cesses
ac-ces-sible ac-cess-ing ac-ci-dentally ac-com-modate ac-com-plished ac-cord-ance ac-count
ac-counts ac-cu-mu-lated ac-cu-racy ac-cu-rate ac-cu-rately ach-ieve ach-ieved ac-quire across
ac-tion ac-tions ac-ti-vate ac-ti-vated ac-tive ac-tual adap-tive add-ing ad-di-tion-ally
ad-dressed ad-dresses ad-dress-ing ad-jacent ad-just ad-justed ad-min-istrative adopt-ed
ad-vance ad-vanced ad-ver-tised ad-ver-tise-ment ad-vice af-fect af-fected af-fect-ing af-fects
against agents ag-gregate al-go-rithm al-go-rithms aliased ali-ases ali-as-ing aligned
align-ment al-lo-cate al-lo-cated al-lo-cates al-lo-cat-ing al-lo-ca-tion al-lo-ca-tions
al-low-able al-lowed al-low-ing al-lows al-most al-pha-betic al-ready al-tered al-ter-nate
al-ter-nation al-to-gether al-ways am-bi-guity am-big-uous amount amounts anal-o-gous an-a-lysed
an-chor anch-ored an-chors anon-y-mous an-oth-er an-swer an-swers any-one any-thing any-way
any-where ap-pear ap-peared ap-pear-ing ap-pears ap-pend ap-pended ap-pend-ing ap-pends ap-plied
ap-plies ap-ply-ing ap-pre-ciated ap-pro-pri-ately ap-prox-imate ar-bi-tra-rily ar-bi-trary
ar-chive ar-chived ar-chives arith-metic around ar-range ar-rays ar-rive ar-rives ar-ticle
ar-ticles as-cend-ing ask-ing as-pects as-sert as-serted as-ser-tion as-ser-tions as-sess
as-sign as-signed as-sign-ing as-signs as-so-ciate as-so-ciated as-so-ciates as-so-cia-tive
as-sume as-sumed as-sumes as-sum-ing as-ter-isk asyn-chro-nous asyn-chronously atom-ic at-tach
at-tached at-tack at-tack-er at-tacks at-tempt at-tempted at-tempt-ing at-tempts at-trib-ute
at-trib-utes au-thenti-cate au-thenti-cated au-thenti-cat-ing au-thenti-ca-tion au-thenti-ca-tor
au-thor au-thor-ization au-thorized au-thors au-to-mated au-to-mati-cally aux-il-iary
avail-ability aver-age avoid-ed avoid-ing avoids back-ing back-space back-spaces back-tracking
back-up back-ups back-ward back-wards bal-anced ban-ner bar-ney bat-tery be-cause be-come
be-comes be-fore be-gins be-half be-have be-haves be-hind be-lieve be-long be-long-ing be-longs
be-sides bet-ter be-tween be-yond bi-naries bi-na-ry bind-ing bind-ings bit-wise blanks blessed
bless-ing blocked block-ing blocks bod-ies boot-strap bot-tom bounce boun-da-ries bra-ces
brack-et brack-eted brack-ets branch branch-es break-ing breaks bridge brief-ly bro-ken brought
brows-er buck-et buck-ets buf-fer buf-fered buf-fer-ing buf-fers builds bun-dle bun-dled
bun-dler bun-dles by-pass cach-ed ca-ches cach-ing cal-cu-lated cal-cu-lation called call-er
call-ing can-cel can-not can-on-ical ca-pa-bilities ca-pa-ble cap-i-tal cap-ture cap-tured
cap-tures cap-tur-ing care-ful care-fully car-riage cat-e-go-ries caught caused caus-es caus-ing
cau-tion cav-eats cen-ter cer-tain cer-tif-i-cate cer-tif-i-cates chance change changed changes
chang-ing chan-nel chan-nels chap-ter char-ac-ter-istics checked check-er check-ing check-out
checks choice choices choose choo-ses chop-ped chos-en chunks ci-pher ci-phers cir-cu-lar
cir-cum-flex clari-ty classes clas-si-fication clause clean-ly clean-up cleared clear-ly clears
cli-ent cli-ents cloned clon-ing closed close-ly clos-er closes clos-ing clo-sure clo-sures
clus-ter cod-ing co-erce col-lat-ing col-la-tion col-lect col-lected co-lons col-ors col-umn
col-umns com-bine com-bined com-bin-ing com-ing com-mas com-ment com-ments com-mit com-mits
com-mit-ters com-mon com-monly com-mu-ni-ca-tion com-mu-ni-ca-tions com-mun-ity com-pact
com-pare com-pared com-pares com-par-ing com-pi-la-tion com-pile com-piled com-piles compil-ing
com-ple-ment com-pleted com-pletely com-pleter com-pleters com-plet-ing com-pletion com-pletions
com-plex com-pliance com-pliant com-posed com-pound com-press com-pressed com-presses
com-press-ing com-pression com-pute com-puted con-catenated con-catenation con-cept con-cepts
con-cern con-cerns con-currency con-di-tional con-fig-uration con-fig-urations con-figure
con-figured con-figures con-figur-ing con-firmation con-flict con-flicts con-form con-forms
con-fuse con-fused con-fus-ing con-fusion con-junction con-nect con-nected con-nect-ing
con-nects con-sec-utive con-sid-erably con-sid-erations con-sid-ered con-sist con-sistency
con-sistently con-sist-ing con-sists con-sole con-stant con-stants con-straint con-straints
con-struct con-structed con-struct-ing con-structor con-structors con-structs con-sult
con-sulted con-sume con-sumed con-tact con-tain con-tained con-tain-ing con-tains con-tent
con-tents con-text con-texts con-tinuation con-tinued con-tract con-trast con-tributed con-trol
con-trols con-venience con-venient con-ven-tional con-version con-versions con-vert con-verted
con-vert-ing con-verts cook-ies cop-ied cop-ies copy-ing copy-right cor-rect cor-rected
cor-rec-tion cor-rec-tions cor-rectly cor-re-spond-ing cor-rupt cor-rupted cor-rup-tion count-ed
coun-ter coun-ter-parts count-ing coun-try counts cou-ple course cov-ers craft-ed crash-es
crash-ing cre-ate cre-ated cre-ates cre-at-ing cre-a-tion cre-a-tor cre-den-tial cre-den-tials
cred-it cri-teria crit-ical cryp-to-graphic cur-rent cur-rently curs-es cur-sor cus-tom cy-cles
dae-mon dae-mons dam-aged dash-es day-light dec-ade de-cide de-cided de-cides dec-la-ra-tion
dec-la-ra-tions de-clare de-clares de-clar-ing de-code de-coded de-cod-ing de-com-press
de-com-pressed de-com-pression de-creas-ing dec-re-ment dedi-cated de-fault de-faults de-ferred
de-fine de-fined de-fines de-fin-ing def-i-nition def-i-nitions de-layed de-lays del-e-gate
dele-gated de-lete de-leted de-le-tes de-let-ing de-le-tion de-lim-it de-limited de-lim-iter
de-lim-iters de-liv-er de-liv-ered de-liv-eries de-liv-er-ing de-liv-ery de-mand de-note
de-noted de-notes de-pend de-pend-encies de-pend-ency de-pend-ent de-pend-ing de-pends
dep-re-cated dep-re-cation de-rived de-scend-ing de-scribe de-scribed de-scribes de-scrib-ing
de-scrip-tive de-sign des-ignated de-signed de-sir-able de-sired de-spite des-ti-na-tion
des-ti-na-tions de-stroy de-stroyed de-struc-tive de-struc-tor de-struc-tors de-tach de-tached
de-tail de-tails de-tect de-tected de-tection de-tects de-termined de-termin-ing de-vel-oped
de-vel-oper de-vel-opers de-vel-op-ment de-vice de-vices di-ag-nostic di-ag-nostics di-a-lect
di-a-lects dic-tion-aries dic-tionary dif-fer dif-fer-ent dif-fer-ently dif-fers di-gest
di-gests dig-i-tal dig-its di-rect di-rected di-rec-tive di-rec-tives di-rectly di-rec-to-ries
di-rec-tory dis-abled dis-abling dis-allow dis-allowed dis-card dis-carded dis-cards dis-connect
dis-couraged dis-cov-er dis-covered dis-cussed dis-cussion dis-patch dis-play dis-played
dis-play-ing dis-plays dis-tinct dis-tinction dis-tinguish dis-tinguished dis-trib-ute
dis-tributed div-ided docu-ment doc-umentation docu-mented docu-ments dol-lar do-main do-mains
dot-ted dou-ble dou-bled dou-bles driv-er driv-ers drives dump-ed dump-ing du-pli-cate
du-pli-cated du-pli-cates du-ra-tion dur-ing dy-nam-ic dy-nam-ically eas-ier easi-est easi-ly
ech-oed edit-ed ed-it-ing ed-i-tion ed-i-tor ed-i-tors ef-fect ef-fec-tively ef-fects
ef-fi-cient ef-fi-ciently ef-fort ei-ther elapsed el-lip-sis em-u-late em-u-lation en-able
en-abled en-ables en-abling en-cap-su-lated en-cap-su-la-tion en-close en-closed en-clos-ing
en-code en-coded enc-odes en-cod-ing en-coun-ter en-coun-tered en-coun-ters en-cour-aged
en-crypt en-crypted en-crypt-ing en-cryption end-ing en-force en-forced en-gine en-gines
en-hanced en-hance-ments enough en-roll-ment en-sure en-sures en-sur-ing en-tered en-ter-ing
en-ters en-tire en-ti-ties en-tity en-tries en-ve-lope en-vi-ron en-vi-ron-ment en-vi-ron-mental
en-vi-ron-ments equal-ity equals equiv-alent equiv-alents erased er-ro-neous er-ro-neously
er-rors es-cape es-caped es-capes es-cap-ing es-sen-tial es-sen-tially es-tab-lished eval-uated
eval-u-at-ing events ev-ery-one ev-ery-thing ev-ery-where ex-am-ine ex-am-ined ex-am-ines
ex-am-in-ing ex-am-ple ex-am-ples ex-ceed ex-ceeded ex-ceeds ex-cept ex-cess ex-change
ex-clamation ex-clude ex-cluded ex-cludes ex-clud-ing ex-clusion ex-clusions ex-clusive
ex-ecut-able ex-ecut-ables ex-ecute exe-cuted ex-ecutes ex-ecut-ing ex-ecution ex-empt
ex-haustive ex-isted ex-ist-ing ex-ists ex-ited ex-it-ing exod-ist ex-pand ex-panded ex-pand-ing
ex-pands ex-pect ex-pected ex-pect-ing ex-pects ex-pense ex-pira-tion ex-pire ex-pired ex-pires
ex-plain ex-plained ex-plain-ing ex-planatory ex-plicit ex-plicitly ex-ploit ex-ponent ex-port
ex-ported ex-port-ing ex-ports ex-posed ex-press ex-pressed ex-tend ex-tended ex-tends
ex-tension ex-tensions ex-tensive ex-tern ex-ternal ex-tract ex-tracted ex-tract-ing ex-traction
ex-tracts ex-treme fa-cil-i-tate fa-cili-ties fac-tor fac-tors failed fail-ing fail-ure
fail-ures fair-ly fall-back fam-ily fash-ion fast-er faults fea-ture fea-tures feed-back
fetch-ed fields fig-ure fil-led fil-ter fil-tered fil-ter-ing fil-ters fi-nally find-ing
fin-ger-print fin-ger-prints fin-ish fin-ished fin-ishes fire-wall fix-ing flex-i-bility
flex-i-ble float-ing flour-ish flush-ed flush-es flush-ing fold-ed fold-er fold-ing fol-low
fol-lowed fol-lows foot-er foot-print for-bidden forced forces forc-ing fore-ground for-eign
for-ever for-get for-got forked fork-ing for-mal for-mat for-mats formed for-mer for-merly
for-warded for-ward-ing for-ward-ings fourth frac-tion frac-tional frag-ment frag-ments frames
frame-work frame-works free-ing free-ly fre-quency friends func-tion func-tions fur-ther fu-ture
gar-bage gate-way gath-ers gen-eral gen-erally gen-erate gen-erated gen-erates gen-erat-ing
ge-neric get-ting giv-ing glob-al glob-ally grace-fully gram-mar grant-ed gran-ularity
graph-ical graph-ics grate-ful great-er greedy greet-ing group-ed group-ing group-ings groups
guar-an-tee guar-an-teed guar-an-tees hack-ers han-dle han-dled han-dler han-dlers han-dles
han-dling hand-shake hap-pen hap-pened hap-pen-ing hap-pens hard-er hard-ware hash-ed hash-es
hash-ing hav-ing head-er head-ers heav-ily height he-lios help-er help-ful help-ing hid-den
hi-er-archies hi-er-archy high-er high-est high-light high-lighted high-lighting high-ly
his-tor-ic his-tory hold-ing hon-ored hooked hope-fully hor-i-zon-tally host-ing how-ever
hy-phen hy-phens iden-ti-cal iden-ti-cally iden-ti-fier iden-ti-fiers iden-ti-fies iden-ti-fy
iden-ti-fy-ing iden-ti-ties iden-tity ig-nore ig-nor-ed ig-nores ig-nor-ing il-le-gal im-ages
im-me-di-ate im-pact im-ple-ment im-plementation im-plementations im-plemented im-plement-ing
im-ple-ments im-plications im-plicit im-plicitly im-plies im-port im-portant im-ported
im-port-ing im-pose im-posed im-prove im-proved in-active in-advertently in-appropriate in-clude
in-cluded in-cludes in-clud-ing in-clusion in-clusive in-com-ing in-complete in-con-sistencies
in-con-sistent in-correct in-correctly in-crease in-creased in-creases in-creas-ing
in-creas-ingly in-cremented in-crement-ing in-deed in-def-initely in-dent in-dentation in-dented
in-dependent in-dependently in-dexed in-dexes in-dex-ing in-dicate in-dicated in-dicates
in-dicat-ing in-dices in-directly in-dividual in-dividually in-finity in-formation
in-forma-tional in-herit in-herited in-i-tial in-i-ti-alize in-i-tialized in-i-tially
in-i-tiator in-ner-most in-puts in-secure in-sensitive in-sert in-serted in-sert-ing in-sertion
in-serts in-side in-stall in-stallation in-stallations in-stalled in-staller in-stal-ling
in-stalls in-stance in-stances in-stead in-structs in-sufficient in-tact in-teger in-tegers
in-tegral in-tegrated in-tegrity in-tend in-tended in-tent in-ten-tion-ally in-ter-act
in-ter-active in-ter-actively in-ter-cept in-ter-change in-ter-est in-ter-ested in-ter-mediate
in-ternal in-ternally in-ternals in-ter-polate in-ter-po-lated in-ter-polat-ing in-ter-polation
in-ter-pret in-terpreted in-ter-preter in-ter-preters in-ter-pret-ing in-ter-prets in-ter-rupt
in-ter-rupted in-ter-rupts in-ter-section in-ter-val in-ter-vals in-ter-ven-ing in-troduce
in-troduced in-troduces in-valid in-verse in-verted in-vocation in-vocations in-voke in-voked
in-vokes in-vok-ing in-volve in-volved in-volves in-volv-ing is-sued is-sues is-su-ing ital-ic
iter-ate iter-at-ing iter-ation iter-ations it-self joined join-ing keep-ing ker-nel key-board
kil-led know-ing la-bels large-ly la-tency lat-est lat-ter launch launched lay-ers lay-out
lead-er lead-ing leaked leaves leav-ing left-most leg-acy le-git-imate length lengths let-ter
let-ters lev-els lex-ical lex-i-cally lex-icals li-braries li-brary life-time like-ly
lim-i-tation lim-i-tations lim-ited lim-it-ing lim-its linked link-er link-ing list-ed lis-ten
lis-tens list-ing list-ings lit-er-al lit-er-ally lit-er-als lit-tle load-ed load-ing lo-cale
lo-cales lo-cal-ization lo-cal-ize lo-calized lo-cally lo-cate lo-cated locked lock-ing log-ged
log-ging log-i-cal log-ins lon-ger looked look-ing look-up look-ups loop-ing ma-chine ma-chines
mac-ros mag-i-cal mail-box mail-er mail-ing main-ly main-tain main-tained main-tainer
main-tain-ing main-tains mak-ing mal-formed ma-li-cious man-age man-aged man-ag-er man-ages
man-ag-ing man-datory man-i-fest ma-nip-u-late ma-nip-u-lated ma-nip-u-lat-ing ma-nip-u-lation
man-ner man-ual man-ually man-uals mar-gin marked mark-er mark-up mas-ter match-ed match-er
match-es match-ing mat-ter mat-ters max-imal max-imum mean-ing mean-ingless mean-ings meas-ure
meas-ured me-dium mem-ber mem-bers mem-o-ry men-tion mere-ly merged meth-od meth-ods met-ric
met-rics mi-cro-seconds mid-dle mil-li-seconds min-i-mal mi-nute mi-nutes mir-ror mis-lead-ing
mis-match missed miss-ing mis-take mit-i-gate mod-els mod-ern mod-ifi-able mod-ification
mod-ifications modi-fier modi-fiers modi-fies mod-ify mod-ify-ing mod-ule mod-ules mod-ulus
mo-ment moni-tored mon-itor-ing months mor-tal most-ly mo-tion mount-ed mount-ing mounts mov-ing
mul-ti-dimen-sional mul-ti-plication mul-ti-plier mu-tually name-ly nam-ing na-tive nat-u-ral
na-ture near-est near-ly nec-es-sa-rily need-ed need-ing ne-gated neg-ation neg-ative nei-ther
nest-ed nest-ing net-work net-work-ing net-works non-existent non-zero nor-mal nor-mal-ization
nor-mal-ized nor-mally no-ta-tion no-tice no-ti-fi-ca-tion no-ti-fi-ca-tions no-ti-fied no-ti-fy
no-tion num-ber num-bered num-ber-ing num-bers nu-meri-cally nu-mer-ous ob-ject ob-jects
ob-scure ob-served ob-so-lete ob-tain ob-tained ob-vious oc-ca-sion-ally oc-cur-rence
oc-cur-rences oc-curs oc-tets of-fered of-fers of-fi-cial off-set off-sets on-wards opa-que
opened open-ing op-er-and op-er-ands op-er-ate op-er-ates op-er-at-ing op-era-tional
op-por-tun-istic op-posed op-po-site op-ti-mization op-ti-mizations op-ti-mized op-tion
op-tional op-tion-ally op-tions or-dered or-der-ing or-ders or-di-nal or-di-nals ori-ented
ori-gin orig-i-nally or-igi-nated oth-ers out-going out-put out-puts out-side out-standing
over-all over-flow over-flows over-head over-lay over-load over-loaded over-loading over-ride
over-rides over-riding over-view over-write over-writing own-ers own-er-ship pack-age pack-ages
packed pack-et pack-ets pad-ding paired para-graph para-graphs par-al-lel pa-ram-e-ter
pa-ram-e-ters pa-rens pa-rent pa-ren-theses pa-ren-thesis pa-ren-thesised pa-ren-the-sized
par-ity parsed pars-er pars-ers pars-es pars-ing par-ti-al par-ti-ally par-tic-ularly
par-ti-tion par-ti-tion-ing par-ti-tions passed pass-es pass-ing pas-sive pass-word pass-words
patch-es pat-ri-cia pat-tern pat-terns pe-cu-liar pen-al-ty peo-ple per-cent per-cent-age
per-form per-formed per-form-ing per-forms per-haps pe-ri-od pe-ri-odi-cally per-ma-nent per-mit
per-mits per-mit-ted per-sist per-sis-tent per-son per-son-al per-son-alities per-sons phrase
picked pic-ture pieces pipe-line pipe-lines pipe-lining placed pla-ce-holder pla-ces plac-ing
plat-form plat-forms please point-ed point-er point-ers points pol-i-cies pol-i-cy popu-lated
port-ability port-able port-ably port-ed por-ters port-ing por-tion por-tions posi-tioned
pos-itive pos-si-bil-ities pos-si-ble pos-si-bly post-ed post-fix post-master po-ten-tially
pow-er-ful pow-ers prac-tice pre-cede pre-ceded prec-e-dence pre-cedes pre-ced-ing pre-cise
pre-cisely pre-cision pre-defined pred-i-cate pred-i-cates pre-fer pref-erable pre-ferred
pre-fix pre-fixes pre-fix-ing pre-pared pre-par-ing pres-ence pres-ent pre-sented pres-ents
pre-serve pre-served pre-serves pre-serv-ing pre-set press-ed pre-sum-ably pre-tend pret-ty
pre-vent pre-vented pre-vent-ing pre-vents pre-vious pri-maries pri-mar-ily pri-mary prin-ci-ple
print-ed print-er print-ers print-ing prints pri-or-ities pri-vacy pri-vate priv-ileged probes
prob-lem prob-lems pro-ceed pro-ceeds proc-ess proc-essed proc-esses proc-ess-ing pro-cess-or
pro-cess-ors pro-duce pro-duced pro-duces pro-duc-ing prod-uct pro-file pro-files profil-ing
pro-gram pro-grammer pro-grammers pro-grams prog-ress pro-hibited proj-ect proj-ects prompt
prompt-ed prompt-ing prompts prop-agate propa-gated prop-er prop-erly prop-er-ties prop-erty
pro-tect pro-tected pro-to-col pro-to-cols pro-to-type pro-to-types pro-vide pro-vided pro-vider
pro-viders pro-vides pro-vid-ing pseu-do pub-lic pub-licly pub-lished punc-tu-a-tion pure-ly
pur-pose pur-poses push-ed push-es push-ing put-ting quali-fied quali-fier quali-fiers qual-ify
quan-ti-fier quan-ti-fiers quer-ies queued queues quick-ly quo-tas quo-ta-tion quot-ed quotes
quot-ing ra-coon raised rais-es ran-dom ran-domly rang-es rare-ly rath-er reach-able reached
reach-es read-ability read-er read-ers read-ing real-ly rea-son rea-son-ably rea-sons re-build
re-ceive re-ceived re-ceiver re-ceives re-ceiv-ing re-cent re-cently rec-ipe re-cip-i-ent
re-cip-i-ents rec-og-nize rec-og-nized rec-og-nizes rec-om-mended re-compile re-cord re-corded
re-cord-ing re-cords re-cov-er re-cov-ery re-curse re-cursion re-cursive re-cursively re-define
re-defined re-direct re-directed re-direction re-directions re-directs re-dis-tribute re-duce
re-duced re-duces re-dundant ref-er-enced ref-er-enc-ing ref-er-ent re-ferral re-ferrals re-fers
re-flect re-flects re-fresh re-freshed re-fuse re-fuses re-gard re-garded re-gard-ing
re-gard-less re-gion re-gions reg-is-ter reg-is-tered reg-is-ters reg-is-tra-tion reg-is-try
re-gression re-ject re-jected re-jects re-lated re-lat-ing re-la-tional rel-a-tive re-lease
re-leased re-leases rel-e-vant re-li-able re-li-ably re-lies re-load re-ly-ing re-main
re-mainder re-main-ing re-mains re-membered re-mote re-motely re-moval re-move re-moved re-moves
re-mov-ing re-name re-named re-nam-ing ren-der ren-dered ren-der-ing re-pair re-peat re-peatedly
re-place re-placed re-place-ment re-place-ments re-places re-plac-ing rep-li-ca re-plicated
rep-li-cation re-plies re-port re-ported re-port-ing re-ports re-pository rep-re-sent
rep-re-senta-tion rep-re-senta-tions rep-re-sented rep-re-sent-ing rep-re-sents re-quest
re-quested re-quest-ing re-quests re-quire re-quired re-quires re-quir-ing re-served re-sets
re-sides re-size re-solve re-solved re-solver re-solves re-solv-ing re-source re-sources
re-spect re-spected re-spective re-spectively re-spond res-ponder re-sponds re-sponse re-sponses
re-spon-si-bility re-spon-sible re-start re-started re-starts re-store re-stored re-stores
re-stor-ing re-strict re-stricted re-striction re-strictions re-stricts re-sult re-sultant
re-sulted re-sult-ing re-sults re-sume re-tain re-tained re-tries re-trieve re-trieved re-turn
re-turn-ing re-turns reused re-verse re-versed re-vert re-vised re-vision re-voked re-writ-ing
right-most rights ro-bust root-ed ro-tate ro-tated ro-ta-tion rough-ly round-ed rout-er routes
rou-tine rou-tines rout-ing run-ning safe-ly safe-ty sam-ple sam-ples sand-box sat-isfied
sat-isfy sav-ing say-ing sca-lar sca-lars scal-ing sched-uled sched-ul-ing sche-ma scheme
schemes scop-ed scopes scop-ing scratch screen script script-ing scripts scroll scroll-ing
search searched search-es sec-ond sec-on-dary sec-onds se-cret se-crets sec-tion sec-tions
sec-tor sec-tors se-cure se-curity seg-ment seg-men-ta-tion seg-ments se-lect se-lected
se-lect-ing se-lectively se-lector se-lects se-man-tics sem-aphore sem-aphores sem-i-colon
sem-i-colons send-er send-ing sen-si-tive sen-tence sep-a-rate sep-a-rated sep-a-rat-ing
se-quence se-quences se-quen-tial se-quen-tially se-ri-al ser-ies se-ri-ous serv-er serv-ers
serves serv-ice serv-ices ses-sion ses-sions set-ting set-tings sev-eral shad-ow shared shares
shar-ing she-bang shells shift-ed ship-ped short-er short-hand should show-ing shut-down sig-nal
sig-nals sign-ed sig-nificantly sign-ing si-lence si-lent si-lently sim-ilar sim-ilarly sim-ple
sim-pler sim-plified sim-ply si-mul-ta-neous si-mul-ta-neously sin-gle skip-ping slash-es
sli-ces slight-ly small-er snap-shot snap-shots snip-pet sock-et sock-ets soft-ware sole-ly
sol-ution sol-utions some-how some-one some-thing some-times some-what sort-ed sort-ing source
sourced sour-ces spaces spac-ing sparse spawned speak-ing spe-cial spe-cially spe-cif-ic
spec-i-fi-ca-tion spec-i-fi-ca-tions speci-fier speci-fiers speci-fies spec-i-fy spec-i-fy-ing
spell-ing splice splits split-ting spu-rious square sta-ble stacked stacks stamps stand-ard
stand-ards stand-out stands start-ed start-ing starts stat-ed states stat-ic stat-ically
sta-tistics sta-tus sticky stop-ped stop-ping stor-age stor-ed stores stor-ing strange stream
stream-ing streams strength strict strict-ly string strings strong strong-ly struc-tured styles
sub-class sub-ject sub-jected sub-mission sub-mit sub-ordinate sub-pattern sub-patterns
sub-script sub-script-ing sub-scription sub-scripts sub-section sub-sequent sub-sequently
sub-set sub-stitute sub-stituted sub-stitutes sub-stitution sub-stitutions sub-system
sub-systems sub-tle sub-type suc-ceeded suc-cess suc-cess-fully suc-ces-sive suf-fi-cient
suf-fi-ciently suf-fix suf-fixes sug-gested suit-able suit-ably suites sum-mary su-pe-ri-or
sup-plies sup-ply sup-ply-ing sup-port sup-ported sup-port-ing sup-ports sup-pose sup-posed
sup-press sup-pressed sup-presses sur-pris-ing sur-ro-gate sur-rounded sus-pend sus-pended
switch switch-ed switches switch-ing sym-bol sym-bols sym-metric syn-chro-ni-za-tion
synchron-ized syn-o-nym syn-on-ymous syn-o-nyms syn-opsis syn-tac-tic syn-tac-ti-cally syn-tax
syn-taxes sys-tem sys-tems ta-bles tag-ged taint-ed taint-ing tak-ing tar-get tar-gets
tech-ni-cal tech-ni-que tech-ni-ques tem-plate tem-plates tem-po-ra-ries tem-po-ra-rily
ter-mi-nal ter-mi-nals ter-mi-nate ter-mi-nated ter-mi-nates ter-mi-nat-ing ter-mi-nation
ter-nary test-ed test-ing tex-tual thanks there-fore there-of things thinks though thought
thread thread-ed thread-ing threads thresh-old through thrown throws tick-et tick-ets timers
tim-ing to-geth-er tog-gle to-kens to-tally to-wards traced trac-ing tracked track-er track-ing
tracks traf-fic trail-ing trans-action trans-actions trans-fer trans-ferred trans-fers
trans-form tran-sition trans-late trans-lated trans-lates trans-lation trans-lations
trans-literation trans-mission trans-mit trans-parent trans-parently trans-port tra-versal
tra-verse treat-ed treat-ing treats tricky trig-ger trig-gered trig-gers triv-i-al trou-ble
trun-cate trun-cated trun-cat-ing trun-ca-tion trust-ed try-ing tun-nel turned tu-to-rial
type-set typ-ing un-able un-affected un-ambiguous un-as-signed un-authenticated un-available
un-bound un-com-pressed un-con-di-tion-ally un-defined un-deliverable un-der-line un-der-lined
un-der-lying un-der-score un-der-scores un-der-stand un-der-stands un-der-stood un-documented
un-done un-expected uni-fied un-in-tended unique uni-ver-sal un-less un-like un-likely
un-limited un-link un-load un-lock un-locked un-modified un-mounted un-opened un-pack un-packed
un-privileged un-qualified un-quoted un-reachable un-readable un-related un-reported un-safe
un-signed un-specified un-successful un-supported un-trusted un-used un-usual up-date up-dated
up-dates up-dat-ing up-grade up-graded up-grad-ing up-load usa-ble use-ful use-less usu-ally
util-ities val-i-date va-li-dated val-i-dat-ing val-i-dation val-idity val-ues var-i-a-ble
var-i-a-bles var-iant var-iants var-ies va-ri-e-ty var-i-ous vec-tor ven-dor ver-ba-tim ver-bose
ver-bo-sity ver-ification veri-fies ver-ify ver-ify-ing ver-sion ver-sions ver-sus ver-ti-cal
vi-brant viewed view-ing vir-tual vis-u-al vol-ume vol-umes vol-un-tarily vul-ner-abilities
want-ed warned warn-ing warn-ings watch-dog weak-en weight wel-come what-ever when-ever
where-abouts where-as wher-ever wheth-er which-ever wide-ly win-dow win-dows wish-es with-in
with-out worked wrap-ped wrap-per wrap-ping writ-able writ-er writ-ers writes writ-ing writ-ten
yields your-self ze-roes zom-bie
";

#[test]
fn measured_words_break_only_where_hancom_breaks_them() {
    let mut wrong = Vec::new();
    for measured in HANCOM_MEASURED_WORDS
        .split_whitespace()
        .chain(HANCOM_MEASURED_MORE.split_whitespace())
    {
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
