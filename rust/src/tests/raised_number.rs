//! Article 3¹ stands inside article 3 or loses its raised 1, and both readings agree on that.

use super::*;

const CODE: &str = "raised_number_without_case";

/// An act with this as its last article. The configuration has no name for a paragraph without a
/// number, so the reader passes over `p`.
fn act(article: &str) -> Tide {
    let whole = Tide::with(article);
    let conf = whole.conf.replace(
        "other = [",
        r#"other = [{ element = "b", in = ["p"] }, { element = "sup", in = ["b", "p", "shown"] }, { element = "shown", in = ["article"] },"#,
    );
    let law = whole.law.replace("An <i>old</i> tide.", "An old tide.");
    Tide { conf, law, ..whole }
}

#[test]
fn an_article_that_holds_another_needs_a_case_for_what_follows() {
    let nested = |heading: &str| {
        format!(
            "<article number='3'><p>A red tide.</p><p>{heading}</p><para number='1'>No boats.</para>\
             <para number='2'>One day.</para></article>"
        )
    };
    for heading in [
        "<b>§ 3<sup>1</sup>. Calm</b>",
        "<b>\n § 3\n <sup>1</sup>\n . Calm</b>",
        "§ 3¹. Calm",
        "§ 3&#185;. Calm",
        "<![CDATA[§ 3<sup>1</sup>. Calm]]>",
        "§ 3&lt;sup&gt;1&lt;/sup&gt;. Calm",
    ] {
        let problem = act(&nested(heading)).build().problem;
        assert!(
            problem.starts_with(CODE) && problem.contains("3(1)"),
            "{heading}: {problem}"
        );
    }
    for heading in [
        "Calm",
        "§ 3. Calm",
        "§ 4<sup>1</sup>. Calm",
        "§ 13<sup>1</sup>. Calm",
        "§ 1.3<sup>1</sup>. Calm",
        "§ 3 1. Calm",
        "§ 3<sup>a</sup>. Calm",
        "§ 3<b></b>. Calm",
        "m<sup>3</sup> 1",
    ] {
        assert_eq!(act(&nested(heading)).build().problem, "", "{heading}");
    }
}

#[test]
fn an_article_that_lost_its_raised_number_needs_a_case() {
    let shown = "<shown>§ 3<sup>1</sup></shown>";
    let para = "<para number='1'>No boats.</para>";
    for (number, text, asked) in [
        ("3", format!("{shown}{para}"), "3(1)"),
        ("31", format!("{shown}{para}"), "31(1)"),
        ("3", format!("{shown}<p>No boats.</p>"), "3"),
    ] {
        let article = format!("<article number='{number}'>{text}</article>");
        let problem = act(&article).build().problem;
        let named = format!("TIDE A\t{asked}\t");
        assert!(
            problem.starts_with(CODE) && problem.contains(&named),
            "{number}: {problem}"
        );
    }
}

#[test]
fn a_raised_number_inside_a_numbered_paragraph_is_a_reference() {
    let article = "<article number='3'><para number='1'>See § 3<sup>1</sup>.</para></article>";
    let tide = act(article);
    let conf = tide
        .conf
        .replace(r#"["b", "p", "shown"]"#, r#"["b", "p", "shown", "para"]"#);
    assert_eq!(Tide { conf, ..tide }.build().problem, "");
}

#[test]
fn a_case_for_what_follows_a_raised_number_settles_it() {
    let law = "<article number='3'><p>Calm, see § 3¹.</p><para number='1'>No boats.</para>\
               <para number='2'>One day.</para></article>";
    let build = |paragraph: &str, text: &str| {
        one_day(&[], |root, _| {
            let path = root.join("inputs/A.xml");
            let old = fs::read_to_string(&path).unwrap();
            let new = old.replace("</act>", &format!("{law}</act>"));
            fs::write(&path, &new).unwrap();
            swap(
                root,
                "inputs/retrieval.toml",
                &fact(old.as_bytes()),
                &fact(new.as_bytes()),
            );
            let start = new.find(text).unwrap();
            let case = format!(
                r#"[{{title = "calm", work = "TIDE", article = "3", paragraph = "{paragraph}", as_of = "2018-07-01",
                outcome = "found", edition = "A", text = "{text}", start = {start}, end = {}, status = "unknown"}}, {{"#,
                start + text.len()
            );
            let cases = fs::read_to_string(root.join("tests/cases.toml")).unwrap();
            fs::write(
                root.join("tests/cases.toml"),
                cases.replacen("[{", &case, 1),
            )
            .unwrap();
        })
    };
    let built = build("1", "<para number='1'>No boats.</para>");
    assert!(built.is_ok(), "{built:?}");
    let problem = build("2", "<para number='2'>One day.</para>").unwrap_err();
    assert!(problem.starts_with(CODE), "{problem}");
}
