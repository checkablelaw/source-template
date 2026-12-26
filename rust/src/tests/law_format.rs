//! An edition of a law counts as read only when its text is XML of the publisher's own, without
//! HTML, SVG or MathML in it.

use super::*;

const HTML: &str = "http://www.w3.org/1999/xhtml";
const SVG: &str = "http://www.w3.org/2000/svg";
const MATHML: &str = "http://www.w3.org/1998/Math/MathML";

/// The act with this inside the title, where the configuration allows any words.
fn titled(markup: &str) -> Vec<u8> {
    let title = format!("<title>Tides{markup}</title>");
    Tide::default()
        .law
        .replace("<title>Tides</title>", &title)
        .into_bytes()
}

fn rooted(attributes: &str) -> Vec<u8> {
    let root = format!("<act {attributes} id='TIDE'");
    Tide::default()
        .law
        .replace("<act id='TIDE'", &root)
        .into_bytes()
}

fn refusal(law: &[u8]) -> Option<(String, String)> {
    let found = crate::check_law_format(law).err()?;
    let from = String::from_utf8_lossy(&law[found.at..]);
    Some((found.reason.into(), from.chars().take(4).collect()))
}

#[test]
fn an_element_in_html_svg_or_mathml_is_found_by_its_namespace() {
    for law in [
        titled(&format!("<h:p xmlns:h='{HTML}'>x</h:p>")),
        titled(&format!("<p xmlns='{HTML}'>x</p>")),
        titled(&format!("<svg xmlns=\"{SVG}\"/>")),
        titled(&format!("<math\n xmlns = '{MATHML}'/>")),
        titled(&format!("<m:math xmlns:m='{MATHML}'/>")),
        titled(&format!("<a xmlns:h='{HTML}'><b><h:p/></b></a>")),
        titled(&format!(
            "<a xmlns:h='{HTML}'><b xmlns:h='urn:x'/><h:p/></a>"
        )),
        titled("<p xmlns='http&#58;//www.w3.org/1999/xhtm&#x6c;'/>"),
        titled(&format!("<p title='a>b' xmlns='{HTML}'/>")),
        titled("<p xmlns='&a;'/>"),
        titled(&format!(
            "<h:a xmlns:h='urn:x'><b xmlns:h='{HTML}'/><b xmlns:h='{HTML}'><h:p/></b></h:a>"
        )),
        rooted(&format!("xmlns='{HTML}'")),
    ] {
        let found = refusal(&law).map(|(reason, _)| reason);
        let shown = String::from_utf8_lossy(&law).into_owned();
        assert_eq!(
            found.as_deref(),
            Some("html_svg_or_mathml_in_law"),
            "{shown}"
        );
    }
    let law = titled(&format!("<a xmlns:h='{HTML}'><h:p/></a>"));
    assert_eq!(refusal(&law).unwrap().1, "<h:p", "the place of the element");
}

#[test]
fn a_page_or_a_stylesheet_is_no_law_text() {
    let act = Tide::default().law;
    for (law, reason) in [
        (format!("<html>{act}</html>"), "law_is_html"),
        (
            format!("\u{feff}\n<!-- x --><HTML>{act}</HTML>"),
            "law_is_html",
        ),
        (format!("<body>{act}</body>"), "law_is_html"),
        (format!("<!DOCTYPE html><act>{act}</act>"), "law_is_html"),
        (format!("<!doctype HTML PUBLIC 'x'>{act}"), "law_is_html"),
        (
            format!("<?xml-stylesheet href='a.xsl'?>{act}"),
            "stylesheet_in_law",
        ),
        (format!("<?xml-stylesheet?>{act}"), "stylesheet_in_law"),
        (format!("Notice <html>{act}</html>"), "law_is_html"),
        ("1\tThe word <html> in a table.\n".into(), "law_is_html"),
        (format!("Notice <!DOCTYPE act>{act}"), "doctype_in_law"),
        (
            format!("<?xml version='1.1'?><act><p\u{85}xmlns='{HTML}'>x</p></act>"),
            "law_is_not_xml_1_0",
        ),
        (
            format!("1\tNotice\n2\t<p xmlns='{HTML}'>not </p>\n"),
            "html_svg_or_mathml_in_law",
        ),
    ] {
        let found = refusal(law.as_bytes()).map(|(reason, _)| reason);
        assert_eq!(found.as_deref(), Some(reason), "{law}");
    }
}

/// Each of these can hide HTML, a stylesheet or a DOCTYPE from a check that guesses where the broken
/// markup ends.
#[test]
fn markup_that_does_not_close_is_refused_where_it_starts() {
    const ESCAPED: &str = "&#104;ttp://www.w3.org/1999/xhtml";
    let sheet = "<?xml-stylesheet href='a'?>";
    for (markup, from) in [
        (format!("<p title='a<b' xmlns='{ESCAPED}'>x</p>"), "<p t"),
        (format!("<a t='a<b' xmlns:h='{ESCAPED}'><h:p/></a>"), "<a t"),
        ("<p title='a<b' xmlns='&a;'/>".into(), "<p t"),
        (format!("<p xmlns='{HTML}' title=\"a < b\"/>"), "<p x"),
        (format!("<a t='a<?b'>{sheet}</a>"), "<a t"),
        (format!("<a t='<!--'>{sheet}</a>"), "<a t"),
        (format!("<a t='<![CDATA['>{sheet}</a>"), "<a t"),
        ("<a t='<?'><!DOCTYPE act></a>".into(), "<a t"),
        (format!("<a t='<?'><p xmlns='{ESCAPED}'/></a>"), "<a t"),
        (format!("<<![CDATA[ x ]]><p xmlns='{ESCAPED}'/>]]>"), "<<!["),
        (format!("< t='<?'>{sheet}"), "< t="),
        (format!("a < b > c {sheet}"), "< b "),
        (format!("<>{sheet}"), "<><?"),
        (format!("<!-- <p xmlns='{HTML}'/>"), "<!--"),
        ("<p title='a<b' xmlns='urn:x'>x</p>".into(), "<p t"),
        ("<a ='>".into(), "<a ="),
    ] {
        let stated = Some(("law_is_not_well_formed".into(), from.into()));
        assert_eq!(refusal(&titled(&markup)), stated, "{markup}");
    }
}

/// A DOCTYPE can add elements and namespaces that the tags don't show.
#[test]
fn a_doctype_is_refused_whatever_it_holds() {
    let act = Tide::default().law;
    for doctype in [
        "<!DOCTYPE act>".into(),
        "<!doctype act SYSTEM 'a<b'>".into(),
        "<!DOCTYPE\nact SYSTEM 'a<\"b'>".into(),
        "<!DOCTYPE act [<!-- it's -->]>".into(),
        format!("<!DOCTYPE act [<!ENTITY h \"<p xmlns='{HTML}'>not </p>\">]>"),
        format!("<!DOCTYPE act [<!ENTITY h '{HTML}'>]>"),
        format!("<!DOCTYPE act [<!ATTLIST p xmlns CDATA #FIXED '{HTML}'>]>"),
        format!("<!DOCTYPE act [<!ATTLIST act xmlns:h CDATA '{HTML}'>]>"),
    ] {
        let law = format!("<?xml version='1.0'?><!-- x -->\n{doctype}{act}");
        let found = refusal(law.as_bytes());
        let stated = Some(("doctype_in_law".into(), "<!DO".into()));
        let found = found.map(|(reason, from)| (reason, from.to_uppercase()));
        assert_eq!(found, stated, "{law}");
    }
}

/// In such a file the bytes of a tag aren't the ones the check looks for.
#[test]
fn a_file_whose_tags_are_not_in_ascii_is_refused() {
    let page = |encoding: &str| {
        let inside = format!("<act><p xmlns='{HTML}'>not </p></act>");
        format!("<?xml version='1.0' encoding='{encoding}'?>{inside}")
    };
    let wide = |text: &str, big: bool, zeros: usize| -> Vec<u8> {
        let mut bytes = Vec::new();
        for unit in text.bytes() {
            let zeros = std::iter::repeat_n(0, zeros);
            match big {
                true => bytes.extend(zeros.chain([unit])),
                false => bytes.extend([unit].into_iter().chain(zeros)),
            }
        }
        bytes
    };
    let text = page("UTF-16");
    for (law, named) in [
        (wide(&text, false, 1), "UTF-16LE"),
        (wide(&text, true, 1), "UTF-16BE"),
        (
            wide(&format!(" \n{text}"), true, 1),
            "UTF-16BE after spaces",
        ),
        (
            [&b"\xff\xfe"[..], &wide(&text, false, 1)].concat(),
            "UTF-16LE with a mark",
        ),
        (
            [&b"\xfe\xff"[..], &wide(&text, true, 1)].concat(),
            "UTF-16BE with a mark",
        ),
        (wide(&text, false, 3), "UTF-32LE"),
        (wide(&text, true, 3), "UTF-32BE"),
        (
            [&b"\0\0\xfe\xff"[..], &wide(&text, true, 3)].concat(),
            "UTF-32BE with a mark",
        ),
        (b"\x4c\x6f\xa7\x94\x93\x40".to_vec(), "EBCDIC"),
        (
            b"<?xml version='1.0' encoding='ISO-8859-1'?><act/>".to_vec(),
            "UTF-8 that declares ISO-8859-1",
        ),
        (b"<!DOCTYPE html><act>caf\xe9</act>".to_vec(), "a page too"),
        (
            b"<?xml version='1.1' encoding='UTF-7'?><act/>".to_vec(),
            "another version too",
        ),
        (
            page("UTF-7").replace("<p", "+ADw-p").into_bytes(),
            "UTF-7 as it declares",
        ),
        (
            Tide::default()
                .law
                .replace("<act", "<?xml version='1.0' encoding = \"utf-16\"?><act")
                .into_bytes(),
            "UTF-8 that declares UTF-16",
        ),
    ] {
        let found = refusal(&law).map(|(reason, _)| reason);
        assert_eq!(found.as_deref(), Some("law_is_not_utf8"), "{named}");
    }
}

#[test]
fn a_declaration_or_a_bare_name_alone_changes_nothing() {
    for law in [
        titled(""),
        titled("<body>x</body>"),
        titled("<li>x</li><label/><svg/><math/>"),
        titled(&format!("<h xmlns:h='{HTML}'/>")),
        titled("<h t='&lt;&#65;&quot;'>&amp;&#x263a;</h>"),
        titled(&format!("<a xmlns:h='{HTML}'/><h:p xmlns:h='urn:x'/>")),
        titled(&format!("<a xmlns:h='{HTML}'></a><b/>")),
        titled(&format!(
            "<a xmlns:h='urn:x'><b xmlns:h='{HTML}'/><h:p/></a>"
        )),
        titled(&format!("<a b='{HTML}'/><a b=' xmlns=\"{HTML}\"'/>")),
        titled(&format!("<!-- <p xmlns='{HTML}'/> -->")),
        titled(&format!("<![CDATA[<p xmlns='{HTML}'/>]]>")),
        titled("<!-- <?xml-stylesheet href='a'?> -->"),
        titled("<?xml-stylesheets x?>"),
        rooted(&format!("xmlns:h='{HTML}' xmlns:s='{SVG}'")),
        rooted("xmlns='http://www.w3.org/1999/xhtml/other'"),
        [
            &b"\xef\xbb\xbf<?xml version='1.0' encoding='utf-8'?>"[..],
            &titled(""),
        ]
        .concat(),
        b"<?xml version=\"1.0\" encoding=\"US-ASCII\" standalone=\"yes\"?><act/>".to_vec(),
        titled("<!-- <!DOCTYPE act> --><![CDATA[<!DOCTYPE act>]]>"),
        titled("&lt;!DOCTYPE act&gt;"),
        b"\xef\xbb\xbf<?xml version='1.0'?>\n<!-- a --><?p <b?><act>a > b</act >\r\n\t<!-- c --><?q r?> "
            .to_vec(),
        "<wét é='x>'><à/></wét>".into(),
    ] {
        let shown = String::from_utf8_lossy(&law).into_owned();
        assert_eq!(refusal(&law), None, "{shown}");
    }
}

#[test]
fn a_law_is_exactly_one_xml_element() {
    for (law, at) in [
        ("", 0),
        (" \n", 2),
        ("1\tTea.\n", 0),
        ("1\ta < b\n", 0),
        ("{\"a\": 1}", 0),
        ("Tea <act/>", 0),
        ("\n&#32;<act/>", 1),
        ("<act/> tea", 7),
        ("<act/>\u{a0}", 6),
        ("<act/>\u{c}", 6),
        ("<act/><![CDATA[x]]>", 6),
        ("<act/><act/>", 6),
        ("<act/></act>", 6),
        ("</act>", 0),
        ("<act></Act>", 5),
        ("<act></act/>", 5),
        ("<act></act t=''>", 5),
        ("<act><a><b></a></b></act>", 11),
        ("<act><p></act>", 8),
        ("<act><p>", 5),
        ("<!-- x -->", 10),
        (" <?xml version='1.0'?><act/>", 1),
        ("\u{feff}\u{feff}<act/>", 3),
        // A lenient reader takes the words behind a broken name, up to `?>`, as markup.
        (
            "<act><?<!-- --><p xmlns='http://www.w3.org/1999/xhtml'/><?a?></act>",
            5,
        ),
        ("<act><?xml-stylesheet&s?></act>", 5),
        ("<act><? xml-stylesheet?></act>", 5),
        ("<act><??></act>", 5),
        ("<act><?></act>", 5),
        ("<act><?xml-stylesheet'href='a'?></act>", 5),
        ("<act><?xml-stylesheet\u{c}href='a'?></act>", 21),
        ("<act><!-- a --!><p/> --></act>", 5),
        ("<act><!-- a ---></act>", 5),
        ("<act><1/></act>", 5),
        ("<act><p\"/></act>", 5),
        ("<act><p\u{85}t='x'/></act>", 5),
        // The same goes for an attribute that XML doesn't allow.
        (
            "<act><p a=b xmlns='http://www.w3.org/1999/xhtml'/></act>",
            5,
        ),
        ("<act><p xmlns=http://www.w3.org/1999/xhtml/></act>", 5),
        (
            "<act><p /xmlns:h='http://www.w3.org/1999/xhtml'><h:p/></p></act>",
            5,
        ),
        ("<act><p a xmlns='urn:x'/></act>", 5),
        ("<act><p a='b'xmlns='urn:x'/></act>", 5),
        ("<act><p a='b' a='c'/></act>", 5),
        (
            "<act><p xmlns='http://www.w3.org/1999/xhtml' xmlns='urn:x'/></act>",
            5,
        ),
        ("<act><p xmlns=`http://www.w3.org/1999/xhtml`/></act>", 5),
        ("<act><p a='b',xmlns='urn:x'/></act>", 5),
        ("<act><p = xmlns='urn:x'/></act>", 5),
        ("<act><wét/><p xmlns:h\u{85}='urn:x'/></act>", 12),
        ("<act><p a\u{c}='b'/></act>", 9),
        ("<act><p/ ></p></act>", 5),
        ("<?xml v'ersion='1.0'?><act/>", 0),
        ("<?xml encoding='utf-8' version='1.0'?><act/>", 0),
        ("<?xml?><act/>", 0),
        ("<?xml version='1.0' standalone='maybe'?><act/>", 0),
        ("<?XML version='1.0'?><act/>", 0),
        ("<act xmlns:h='&a;'/>", 0),
        ("<act><p a='x & y'/></act>", 5),
        ("<act>x &a; y</act>", 5),
        ("<act>x & y</act>", 5),
        ("<wét>x &#0; y</wét>", 6),
        ("<act>x ]]> y</act>", 5),
        ("<act>x \u{b} y</act>", 7),
    ] {
        let found = crate::check_law_format(law.as_bytes()).unwrap_err();
        let stated = ("law_is_not_well_formed", at);
        assert_eq!((&*found.reason, found.at), stated, "{law:?}");
    }
}

#[test]
fn a_reader_says_what_else_a_file_is_and_never_makes_it_a_law() {
    let mut readers = Readers::new(settings(CONF).unwrap(), false);
    let pdf = b"%PDF-1.7\n<< /Type /Catalog >>";
    let reading = readers.read_edition(&titled("")).unwrap().unwrap();
    readers.edition = Box::new(|_| Ok(Err(crate::unreadable("own_reason", 3))));
    let found = readers.read_edition(pdf).unwrap().unwrap_err();
    assert_eq!((&*found.reason, found.at), ("own_reason", 3));
    readers.edition = Box::new(move |_| Ok(Ok(reading.clone())));
    let found = readers.read_edition(pdf).unwrap().unwrap_err();
    assert_eq!((&*found.reason, found.at), ("law_is_not_well_formed", 0));
    // One damaged edition mustn't stop the others.
    readers.edition = Box::new(|_| Err("the reader stopped".into()));
    let found = readers.read_edition(pdf).unwrap().unwrap_err();
    assert_eq!((&*found.reason, found.at), ("law_is_not_well_formed", 0));
}

/// The configuration allows `p` in a title, so only the core's own check can say no.
#[test]
fn a_reader_that_takes_html_never_gets_it_into_the_index() {
    let built = |attributes: &str| {
        let conf = CONF.replace(
            r#"["annex", "article", "para"]"#,
            r#"["title", "annex", "article", "para"]"#,
        );
        let law = String::from_utf8(titled(&format!("<p{attributes}>x</p>"))).unwrap();
        Tide {
            conf,
            law,
            ..Tide::default()
        }
        .build()
    };
    let plain = built("");
    assert_eq!((&*plain.problem, &*plain.outcome), ("", "not_indexed"));
    let page = built(&format!(" xmlns='{HTML}'"));
    assert_eq!(page.outcome, "unsupported_format");
    assert!(page.index.is_none());
}
