use super::*;
use serde_json::{Value, json};

fn sample() -> Value {
    json!({
        "language": "Rust", "status": "changed",
        "aligned_lines": [[0, 0], [1, 1]],
        "chunks": [[{
            "lhs": {"line_number": 0, "changes": [{"start": 3, "end": 4, "content": "a"}]},
            "rhs": {"line_number": 0, "changes": [{"start": 3, "end": 4, "content": "b"}]}
        }]]
    })
}

fn decode(report: Value) -> Result<StructuralDiff> {
    parse("\téa\r\n", "\téb\n", &serde_json::to_vec(&report).unwrap())
}

#[test]
fn byte_ranges_are_checked_against_the_original_utf8_line() {
    let diff = decode(sample()).unwrap();
    assert_eq!(diff.rows.len(), 1);
    let [Some(a), Some(b)] = &diff.rows[0] else {
        panic!()
    };
    assert_eq!((a.number, b.number), (1, 1));
    assert_eq!(a.text, "\téa");
    assert_eq!(&b.text[b.changes[0].clone()], "b");
    for (field, bad) in [
        ("start", json!(2)),
        ("end", json!(5)),
        ("content", json!("x")),
    ] {
        let mut report = sample();
        report["chunks"][0][0]["lhs"]["changes"][0][field] = bad;
        assert!(decode(report).is_err());
    }
}

#[test]
fn invalid_alignment_and_mismatched_line_numbers_fail_closed() {
    for invalid in [
        json!([[1, 0]]),
        json!([[0, 0], [0, 1]]),
        json!([[0, 0], [null, null]]),
        json!([]),
    ] {
        let mut report = sample();
        report["aligned_lines"] = invalid;
        assert!(decode(report).is_err());
    }
    let mut report = sample();
    report["chunks"][0][0]["lhs"]["line_number"] = json!(77);
    assert!(decode(report).is_err());
    assert!(parse("", "", b"not json").is_err());
}

#[test]
fn chunk_order_does_not_control_row_order_or_duplicate_context() {
    let report = json!({
        "status":"changed", "language":"Rust",
        "aligned_lines":[[0,0],[null,1],[1,2],[2,3],[3,4],[4,5],[5,6],[6,7],[7,8],[8,null],[9,9]],
        "chunks":[
            [{"lhs":{"line_number":8,"changes":[{"start":0,"end":1,"content":"x"}]}}],
            [{"rhs":{"line_number":1,"changes":[{"start":0,"end":1,"content":"y"}]}}]
        ]
    });
    let diff = parse(
        "a\nb\nc\nd\ne\nf\ng\nh\nx\n",
        "a\ny\nb\nc\nd\ne\nf\ng\nh\n",
        &serde_json::to_vec(&report).unwrap(),
    )
    .unwrap();
    assert!(diff.rows[1][0].is_none());
    assert_eq!(diff.rows[1][1].as_ref().unwrap().number, 2);
    assert!(diff.rows[5].iter().all(Option::is_none));
    let last = diff.rows.last().unwrap();
    assert!(last[1].is_none());
    assert_eq!(last[0].as_ref().unwrap().text, "x");
}

#[test]
fn non_structural_reports_keep_the_git_patch_available() {
    for report in [
        json!({"status":"changed","language":"Text (exceeded DFT_GRAPH_LIMIT)"}),
        json!({"status":"changed","language":"Text"}),
        json!({"status":"changed","language":"Binary"}),
        json!({"status":"unchanged","language":"Rust"}),
        json!({"status":"created","language":"Rust"}),
        json!({"status":"deleted","language":"Rust"}),
        json!({"status":"changed","language":"Rust"}),
    ] {
        assert!(decode(report).is_err());
    }
}

#[test]
#[ignore = "requires Difftastic 0.72.0"]
fn installed_difftastic_handles_reflow_and_falls_back_on_formatting() {
    let cancel = AtomicBool::new(false);
    let tool = process::executable(&cancel).unwrap();
    let before = "fn f(){draw(a,b);}";
    for (after, edited) in [
        ("fn f() {\n    draw(a, c);\n}\n", true),
        ("fn f() {\n    draw(a, b);\n}\n", false),
    ] {
        let output = process::compare(
            &tool,
            std::path::Path::new("-test file.rs"),
            before,
            after,
            &cancel,
        )
        .unwrap();
        let diff = parse(before, after, &output);
        if edited {
            let diff = diff.unwrap();
            assert_eq!(diff.language, "Rust");
            let line = diff.rows[1][1].as_ref().unwrap();
            assert_eq!(&line.text[line.changes[0].clone()], "c");
        } else {
            assert!(
                diff.unwrap_err()
                    .to_string()
                    .contains("No structural changes")
            );
        }
    }
}
