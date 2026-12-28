//! When an index says that it lists every article and paragraph.

use super::*;
use crate::absence::{Evidence, incomplete, ordered, shows_absence};
use crate::scan::Part;
use crate::{OtherText, Unit};

fn days() -> Vec<(String, Value)> {
    vec![
        ("effective_from".into(), Value::Null),
        ("retroactive_amendments".into(), Value::Array(Vec::new())),
    ]
}

/// Builds with a reader that states the days, takes `text` for a text outside the articles and
/// leaves out the articles in `skipped`.
fn build(tide: Tide, text: Option<&str>, skipped: &'static [&'static str]) -> Built {
    let place = text.map(|text| {
        let start = tide.law.find(text).unwrap();
        (start, start + text.len())
    });
    let change: Change = Box::new(move |reading| {
        reading
            .units
            .retain(|unit| !skipped.contains(&&*unit.article));
        for unit in &mut reading.units {
            unit.more = days();
        }
        let text = |(start, end)| OtherText {
            kind: None,
            path: "/Text".into(),
            start,
            end,
            status: Status::Unknown,
            more: days(),
        };
        reading.texts = Some(place.map(text).into_iter().collect());
    });
    tide.build_with(Some(change))
}

fn complete(built: &Built) -> Option<bool> {
    let index = built.index.as_ref().expect(&built.problem);
    index.get("complete").and_then(Value::bool)
}

#[test]
fn described_fields_follow_their_xml_owners() {
    let conf = CONF.replace("[reader.second]", "[reader.second]\ncheck_coverage = true")
        .replace("[reader.edition]", r#"[reader.edition]
effective_from = { attribute = "since", paragraphs = "same_status_article" }
headings = { element = "head", label = "type", number = "num", title = "name" }
references = { elements = ["link"], attribute = "to", prefix = "code:", works = ["ACT###"], except = ["notes"] }
retroactive_amendments = { metadata = "notes", element = "change", back_to = "back", date = "day", value = "on", scope = "scope", notice = "notice", editorial = "editor", paragraph = "part", number = "num", paragraphs = "include_article" }
skip = ["notes"]"#)
        .replace(&CONF[CONF.find("other = [").unwrap()..CONF.find("[reader.second]").unwrap()], "other = \"any\"\n");
    let reader = settings(&conf).unwrap().edition.unwrap();
    let xml = "<act id='TIDE' edition='A'><head><name>High <i>&amp;</i> low</name></head>
        <article number='1' status='valid' since='2024-02-29'><head><num>1</num></head>
        <para number='1'><link to='code:ACT123&amp;x'/><link to='code:ACT1234'/><notes/></para>
        <para number='2' status='gone'>Dry</para><notes><link to='code:ACT999'/>
        <change back='2020-01-01'><part><num>2</num></part></change></notes></article>
        <article number='2'>Dry<notes/></article></act>";
    let reading = reader.read(xml.as_bytes()).unwrap();
    let field = |i: usize, name: &str| {
        &reading.units[i]
            .more
            .iter()
            .find(|(key, _)| key == name)
            .unwrap()
            .1
    };
    assert_eq!(field(1, "effective_from").text(), Some("2024-02-29"));
    for i in [2, 3] {
        assert_eq!(field(i, "effective_from").text(), Some("unknown"));
    }
    assert_eq!(
        field(1, "headings").array().unwrap()[0]
            .get("title")
            .unwrap()
            .text(),
        Some("High & low")
    );
    assert_eq!(
        field(0, "references"),
        &Value::Array(vec![crate::json::object([
            ("work", "ACT123".into()),
            ("jci", "code:ACT123&x".into())
        ])])
    );
    assert_eq!(field(1, "references"), field(0, "references"));
    let parts = field(1, "retroactive_amendments").array().unwrap()[0]
        .get("paragraphs")
        .unwrap()
        .array()
        .unwrap();
    assert_eq!(parts[0].get("number").unwrap().text(), Some("2"));
    assert_eq!(field(2, "retroactive_amendments").text(), Some("unknown"));
    assert_eq!(field(3, "retroactive_amendments"), &Value::Array(vec![]));
    for broken in [
        xml.replace("2024-02-29", "2023-02-29"),
        xml.replace("<para number='1'", "<para since='2020-01-01' number='1'"),
        xml.replace("</act>", "<change/></act>"),
        xml.replace("</head>", "</head><head/>"),
    ] {
        assert!(reader.read(broken.as_bytes()).is_err());
    }
}

#[test]
fn an_index_is_complete_only_when_both_readings_account_for_everything() {
    let annex = "<annex>Seals sleep here.</annex>";
    for (add, text, skipped, wanted) in [
        ("", None, &[][..], true),
        (annex, Some(annex), &[], true),
        (annex, None, &[], false),
        ("", None, &["2"], false),
    ] {
        let built = build(Tide::with(add), text, skipped);
        assert_eq!(complete(&built), Some(wanted), "{add} {skipped:?}");
        // It asks for article 7, which nobody stated absent.
        let outcome = match wanted {
            true => "absent_in_edition",
            false => "not_indexed",
        };
        assert_eq!(built.outcome, outcome, "{add} {skipped:?}");
    }
    let loose = Tide {
        loose: Some("<annex/>"),
        ..Tide::default()
    };
    assert_eq!(complete(&build(loose, None, &[])), Some(false));
}

#[test]
fn a_described_schedule_covers_only_its_own_words() {
    let annex = "<annex path='/Schedule' status='planned'><p>Spring tides.</p></annex>";
    for extra in ["", "<aside>Local exceptions.</aside>"] {
        let mut tide = Tide::with(&format!("{annex}{extra}"));
        tide.conf = CONF.replace("[reader.second]", "[reader.second]\ncheck_coverage = true")
            .replace("[reader.edition]", "[reader.edition]\npath = \"@path\"\ntexts = [{element = \"annex\", in = [\"act\"]}]")
            .replace("other = [", "other = [\n  {element = \"aside\", in = [\"act\"]},");
        tide.law = tide
            .law
            .replace("number='1' status='valid'", "number='1' path='/A'")
            .replace(
                "number='2' status='gone'",
                "number='2' status='gone' path='/B'",
            )
            .replace("para number='1'", "para number='1' path='/A/1'")
            .replace("para number='2'", "para number='2' path='/A/2'");
        let start = tide.law.find(annex).unwrap();
        let built = tide.build();
        assert_eq!(complete(&built), Some(extra.is_empty()), "{}", built.lines);
        let index = built.index.unwrap();
        let [text] = index.get("texts").unwrap().array().unwrap() else {
            panic!()
        };
        assert_eq!(text.get("path").and_then(Value::text), Some("/Schedule"));
        assert_eq!(
            text.get("status").and_then(Value::text),
            Some("not_yet_in_force")
        );
        assert_eq!(text.get("start").and_then(Value::offset), Some(start));
        assert_eq!(
            text.get("end").and_then(Value::offset),
            Some(start + annex.len())
        );
    }
}

#[test]
fn described_coverage_keeps_unknown_days_and_does_not_invent_paragraphs() {
    let tide = Tide {
        absent: ("2", Some("1")),
        conf: CONF.replace("[reader.second]", "[reader.second]\ncheck_coverage = true"),
        ..Tide::default()
    };
    let built = tide.build_with(Some(Box::new(|_| {})));
    assert_eq!(complete(&built), Some(true));
    assert_eq!(built.outcome, "not_indexed");
    let units = built.index.as_ref().unwrap().get("units").unwrap();
    for row in units.array().unwrap() {
        for key in crate::more::DAYS {
            assert_eq!(row.get(key).and_then(Value::text), Some("unknown"));
        }
    }
}

/// The table that the Engine tests with too: laws that hold or bring in something neither reading
/// sees, and ordinary ones beside them that have to stay complete.
#[test]
fn law_in_an_attribute_an_instruction_or_a_comment_keeps_an_index_from_being_complete() {
    let conf = CONF
        .replace(
            r#""para", in = ["article"]"#,
            r#""para", in = ["article", "item", "paras"]"#,
        )
        .replace(
            r#"{ element = "title", in = ["act"] },"#,
            r#"{ element = "title", in = ["act", "section", "article", "item"] },
  { element = "item", in = ["article", "item"] },
  { element = "paras", in = ["article"] },
  { element = "section", in = ["act"] },"#,
        );
    let table = Value::parse(include_bytes!("hidden_law_cases.json")).unwrap();
    let act = table.get("act").and_then(Value::text);
    assert_eq!(act, Some(&*Tide::default().law));
    let mut wrong = Vec::new();
    for case in table.get("cases").and_then(Value::array).unwrap() {
        let text = |key| case.get(key).and_then(Value::text);
        let leak = |text: &str| &*Box::leak(text.to_string().into_boxed_str());
        let plain = Tide::with(text("add").unwrap());
        let tide = Tide {
            law: format!("{}{}", text("before").unwrap_or_default(), plain.law),
            conf: conf.clone(),
            absent: (leak(text("article").unwrap()), text("paragraph").map(leak)),
            ..plain
        };
        let name = text("name").unwrap();
        let wanted = case.get("complete").and_then(Value::bool);
        if text("text").is_none() {
            let described = Tide {
                law: tide.law.clone(),
                conf: conf.replace("[reader.second]", "[reader.second]\ncheck_coverage = true"),
                absent: tide.absent,
                ..Tide::default()
            };
            let built = described.build_with(Some(Box::new(|_| {})));
            if complete(&built) != wanted || Some(&*built.outcome) != text("outcome") {
                wrong.push(format!("described {name}: {}", built.outcome));
            }
        }
        let built = build(tide, text("text"), &[]);
        if complete(&built) != wanted || Some(&*built.outcome) != text("outcome") {
            wrong.push(format!("{name}: {}", built.outcome));
        }
    }
    assert_eq!(wrong, Vec::<String>::new());
}

/// What `incomplete` says about an invented law, when both readings find these units and call these
/// texts no law.
fn why(law: &str, units: &[(&str, &str, Option<&str>)], no_law: &[&str]) -> Option<String> {
    let place = |text: &str| {
        let start = law.find(text).expect(text);
        (start, start + text.len())
    };
    let mut parts = Vec::new();
    for (text, article, paragraph) in units {
        let (start, end) = place(text);
        parts.push(Part {
            start,
            end,
            article: Some(article.to_string()),
            paragraph: paragraph.map(str::to_string),
            no_law: false,
            status: Status::Current,
        });
    }
    let units = parts.iter().map(|part| Unit {
        article: part.article.clone().unwrap(),
        paragraph: part.paragraph.clone(),
        path: format!("/{}", part.start),
        parents: Vec::new(),
        start: part.start,
        end: part.end,
        status: part.status,
        more: Vec::new(),
    });
    let units: Vec<Unit> = units.collect();
    for (start, end) in no_law.iter().map(|text| place(text)) {
        parts.push(Part {
            start,
            end,
            article: None,
            paragraph: None,
            no_law: true,
            status: Status::Unknown,
        });
    }
    let parts = ordered(parts, law.len()).unwrap();
    let evidence = Evidence {
        data: law.as_bytes(),
        units: &units,
        parts: Some(&parts),
        shapes: &["9a".into()],
        loose: &[],
    };
    incomplete(&evidence, &[])
}

/// Here both readings make the same mistake, so comparing the two shows nothing.
#[test]
fn what_both_readings_miss_keeps_an_index_from_being_complete() {
    const ONE: &str = "<art n='1'><p n='1'>Dry.</p><p n='2'>Wet.</p></art>";
    const P1: &str = "<p n='1'>Dry.</p>";
    const P2: &str = "<p n='2'>Wet.</p>";
    let all = [(ONE, "1", None), (P1, "1", Some("1")), (P2, "1", Some("2"))];
    let law = |more: &str| format!("<act>{ONE}{more}</act>");
    let with = |units, more: &str, no_law: &[&str]| {
        why(&law(more), units, &[&["<act>", "</act>"], no_law].concat())
    };
    let title = "<h>Tides</h>";
    assert_eq!(with(&all, title, &[title]), None);

    for more in [
        "<art n='2'>Gone.</art>",
        "<annex><art n='2'>Gone.</art></annex>",
        "<h>Old <p n='3'>Gone.</p></h>",
    ] {
        let said = with(&all, more, &[more]).expect(more);
        assert!(said.contains("the name of an article"), "{said}");
    }
    let said = with(&all[..2], title, &[title, P2]).unwrap();
    assert!(said.contains("the name of an article"), "{said}");
    let alone = [(ONE, "2", None), (P1, "1", Some("1"))];
    let said = with(&alone, title, &[title, P2]).unwrap();
    assert_eq!(said, "1(1) has no article around it");
    for more in [
        "<Art n='2'>Gone.</Art>",
        "<x:art xmlns:x='urn:x' n='2'>Gone.</x:art>",
    ] {
        let annex = format!("<annex>{more}</annex>");
        let said = with(&all, &annex, &[&annex]).expect(more);
        assert!(said.contains("the name of an article"), "{said}");
    }
}

/// What `incomplete` says when article 1 has a paragraph and `second` is another article.
fn beside_one(
    second: &str,
    label: &str,
    inner: &[(&str, &str)],
    no_law: &[&str],
) -> Option<String> {
    let one = "<art><p>Dry.</p></art>";
    let law = format!("<act>{one}{second}</act>");
    let mut units = vec![
        (one, "1", None),
        ("<p>Dry.</p>", "1", Some("1")),
        (second, label, None),
    ];
    units.extend(inner.iter().map(|&(text, own)| (text, label, Some(own))));
    why(&law, &units, &[&["<act>", "</act>"], no_law].concat())
}

#[test]
fn a_label_that_isnt_written_as_a_question_would_write_it_leaves_doubt() {
    let article = |label| beside_one("<art>Ebb.</art>", label, &[], &[]);
    for label in ["2", "8a", "2bis"] {
        assert_eq!(article(label), None, "{label}");
    }
    for label in ["2-4", "(2)", "2.", "8A", "8 a", "77ff"] {
        let wanted = format!("{label} can stand for more than one, or has another spelling");
        assert_eq!(article(label), Some(wanted));
    }
    assert_eq!(article("01").as_deref(), Some("01 is there twice"));
    let second = "<art><p>Ebb.</p></art>";
    let paragraph = |label| beside_one(second, "2", &[("<p>Ebb.</p>", label)], &[]);
    for label in ["1", "12", "2a", "2bis"] {
        assert_eq!(paragraph(label), None, "{label}");
    }
    for label in [
        "(1)", "2.", "03", "1(a)", "ii", "1o", "3rd", "1.2", "2A", "1-3", "1 bis", "a", "2ff",
    ] {
        let wanted = format!("2({label}) can stand for more than one, or has another spelling");
        assert_eq!(paragraph(label), Some(wanted));
    }
    // Here the file counts on to 77ff, so it's one article.
    let letters = [
        ("<art>Dry.</art>", "77ee", None),
        ("<art>Wet.</art>", "77ff", None),
    ];
    let law = "<act><art>Dry.</art><art>Wet.</art></act>";
    assert_eq!(why(law, &letters, &["<act>", "</act>"]), None);
    let raised = beside_one("<art>Article 2<sup>1</sup> Ebb.</art>", "2", &[], &[]).unwrap();
    assert!(raised.contains("raised number"), "{raised}");
}

/// Beside its paragraphs, any words of an article can be one more paragraph, or another article.
#[test]
fn words_beside_the_paragraphs_of_an_article_leave_doubt() {
    let own = ("<p>Ebb.</p>", "1");
    let said = |more: &str, no_law: &[&str]| {
        beside_one(
            &format!("<art><p>Ebb.</p>{more}</art>"),
            "2",
            &[own],
            no_law,
        )
    };
    let title = "<h>Article 2</h>";
    for (more, no_law) in [
        ("", &[][..]),
        (title, &[title]),
        ("<br/> &#8212; <al ></al>", &[]),
    ] {
        assert_eq!(said(more, no_law), None, "{more}");
    }
    let around = "<art><body><p>Ebb.</p></body></art>";
    assert_eq!(beside_one(around, "2", &[own], &[]), None);
    let number = "<num>2</num>";
    for (more, no_law) in [
        ("<alinea><num>2</num>Gone.</alinea>", &[number][..]),
        ("<alinea n='2'>Gone.</alinea>", &[]),
        ("<alinea>a) Gone.</alinea>", &[]),
        ("<x><![CDATA[2. Gone.]]></x>", &[]),
        ("<h>Article 2</h><q>Gone.</q>", &[title]),
        ("&#71;one.", &[]),
        ("&#50;", &[]),
        ("<alinea n='2'><img src='formula.png'/></alinea>", &[]),
        ("<alinea n='2'/>", &[]),
        ("<alinea n='2' text='Gone.'/>", &[]),
        ("<alinea>...</alinea>", &[]),
        ("<alinea><num>2</num>...</alinea>", &[number]),
        ("<x><y/></x>", &[]),
    ] {
        let why = said(more, no_law).expect(more);
        assert!(why.contains("beside its paragraphs"), "{why}");
    }
}

/// A second reading can return the words and the tags of a heading as parts of their own. An image
/// has no words, so among those tags nobody would see it.
#[test]
fn a_heading_in_pieces_counts_as_a_whole_and_an_image_between_tags_doesnt() {
    let said = |more: &str, no_law: &[&str]| {
        let second = format!("<art><p>Ebb.</p>{more}</art>");
        beside_one(&second, "2", &[("<p>Ebb.</p>", "1")], no_law)
    };
    let heading = "<h><l>Article</l> <n s='x'>2</n></h>";
    let pieces = ["<h><l>", "Article", "</l> <n s='x'>", "2", "</n></h>"];
    assert_eq!(said(heading, &pieces), None);
    let image = "<img src='formula.png'/>";
    let inside = format!("<h>Article 2{image}</h>");
    let named = ["<h>", "Article 2", image, "</h>"];
    assert_eq!(said(&inside, &named), None);
    let (beside, tail) = (format!("<h>Article 2</h>{image}"), format!("</h>{image}"));
    let joined = format!("{image}</h>");
    let grouped = format!("<g>2{image}</g>");
    let close = format!("{image}</g>");
    let (number, shut) = ("<num>2</num>", "</alinea>");
    for (open, rest) in [
        ("<alinea text='Gone.'>", number),
        ("<alinea src='formula.png'>", number),
        ("<alinea>", "<num>2</num><?include two.xml?>"),
        ("<alinea src='formula.png'>", "<!-- a > b -->"),
    ] {
        let law = format!("{open}{rest}{shut}");
        let tail = format!("{}{shut}", rest.trim_start_matches(number));
        let parts = [open, number, &tail];
        let parts: Vec<&str> = parts.into_iter().filter(|p| law.contains(p)).collect();
        let why = said(&law, &parts).expect(&law);
        assert!(why.contains("beside its paragraphs"), "{why}");
        // Whoever names the element itself says that it holds no law.
        assert_eq!(said(&law, &[&law]), None);
    }
    for (more, no_law) in [
        (heading, &["<h><l>", "Article", "</l> <n s='x'>", "2"][..]),
        (heading, &["<h><l>", "Article", "2", "</n></h>"]),
        (
            heading,
            &["<h><l>", "Article", "</l> <n s='x'>", "</n></h>"],
        ),
        (&beside, &["<h>", "Article 2", &tail]),
        (&inside, &["<h>", "Article 2", &joined]),
        (&grouped, &["<g>", "2", &close]),
    ] {
        let why = said(more, no_law).expect(more);
        assert!(why.contains("beside its paragraphs"), "{why}");
    }
}

#[test]
fn both_readings_have_to_find_the_same_and_by_another_command() {
    let law = "<act><art><p>Dry.</p></art></act>";
    let part = |text: &str, article: Option<&str>, paragraph: Option<&str>| {
        let start = law.find(text).unwrap();
        Part {
            start,
            end: start + text.len(),
            article: article.map(str::to_string),
            paragraph: paragraph.map(str::to_string),
            no_law: article.is_none(),
            status: Status::Current,
        }
    };
    let parts = vec![
        part("<act>", None, None),
        part("<art><p>Dry.</p></art>", Some("1"), None),
        part("<p>Dry.</p>", Some("1"), Some("1")),
        part("</act>", None, None),
    ];
    let unit = |part: &Part| Unit {
        article: part.article.clone().unwrap(),
        paragraph: part.paragraph.clone(),
        path: format!("/{}", part.start),
        parents: Vec::new(),
        start: part.start,
        end: part.end,
        status: part.status,
        more: Vec::new(),
    };
    let units = [unit(&parts[1]), unit(&parts[2])];
    let said = |units: &[Unit]| {
        let evidence = Evidence {
            data: law.as_bytes(),
            units,
            parts: Some(&parts),
            shapes: &["9a".into()],
            loose: &[],
        };
        incomplete(&evidence, &[])
    };
    assert_eq!(said(&units), None);
    let fewer = said(&units[..1]).unwrap();
    assert!(fewer.starts_with("only the second reading has"), "{fewer}");

    let program = |second: &str| {
        let conf =
            format!("{CONF}\n[reader.programs]\nedition = [\"a\", \"b\"]\nparts = {second}\n");
        Readers::new(settings(&conf).unwrap(), true)
    };
    assert!(program(r#"["a", "b"]"#).one_program);
    assert!(!program(r#"["a", "c"]"#).one_program);
    let conf = CONF.replacen("[reader]", "[reader]\nunit = \"sibling_elements\"", 1);
    assert!(Readers::new(settings(&conf).unwrap(), true).runs);

    let said = |change: fn(&mut Readers)| {
        one_day(&[], |_, readers| {
            change(readers);
            reread(readers, |reading| {
                reading.texts = Some(Vec::new());
                for unit in &mut reading.units {
                    unit.more = days();
                }
            });
        })
        .unwrap()
    };
    let whole = said(|_| {});
    assert!(whole.contains("\ncomplete\t"), "{whole}");
    let changes: [fn(&mut Readers); 2] = [
        |readers| readers.one_program = true,
        |readers| readers.runs = true,
    ];
    for change in changes {
        let said = said(change);
        assert!(said.contains("\nnot complete\t"), "{said}");
    }
}

/// A complete index answers only a question written the way its own labels are. The Engine has to
/// follow the same rule.
#[test]
fn a_question_in_another_spelling_isnt_answered_with_an_absence() {
    let table = Value::parse(include_bytes!("absence_questions.json")).unwrap();
    for set in table.array().unwrap() {
        let list = |name: &str| set.get(name).and_then(Value::array).unwrap();
        let unit = |listed: &Value| {
            let [article, paragraph] = listed.array().unwrap() else {
                panic!("{}", listed.line());
            };
            Unit {
                article: article.text().unwrap().into(),
                paragraph: paragraph.text().map(str::to_string),
                path: "/".into(),
                parents: Vec::new(),
                start: 0,
                end: 1,
                status: Status::Current,
                more: Vec::new(),
            }
        };
        let units: Vec<Unit> = list("listed").iter().map(unit).collect();
        for question in list("questions") {
            let [article, paragraph, absent] = question.array().unwrap() else {
                panic!("{}", question.line());
            };
            assert_eq!(
                Some(shows_absence(
                    &units,
                    article.text().unwrap(),
                    paragraph.text()
                )),
                absent.bool(),
                "{}",
                question.line()
            );
        }
    }
    let two = [
        ("2", None, "found"),
        ("2", Some("1"), "not_indexed"),
        ("02", None, "not_indexed"),
    ];
    for (article, paragraph, outcome) in two {
        let tide = Tide {
            absent: (article, paragraph),
            ..Tide::default()
        };
        let built = build(tide, None, &[]);
        assert_eq!(complete(&built), Some(true));
        assert_eq!(built.outcome, outcome, "{article} {paragraph:?}");
    }
}

/// A day left out isn't a day that the file doesn't give.
#[test]
fn a_case_with_null_needs_a_reader_that_states_the_days() {
    let null = r#"status = "current", effective_from = false"#;
    let problem = one_day(&[], |root, _| {
        swap(root, "tests/cases.toml", r#"status = "current""#, null);
    });
    let problem = problem.unwrap_err();
    let wanted = "effective_from: your reader doesn't state it";
    assert!(problem.contains(wanted), "{problem}");
}
