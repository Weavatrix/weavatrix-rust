//! architecture-10: a function assigned as an object property is governed by
//! `maxFunctionLoc` like any declared function.

use crate::contract_fixture::{contract, verify, write};
use crate::support::GitFixture;
use blazingly_json::json;

#[test]
fn function_valued_properties_are_measured_once() {
    let fixture = GitFixture::new();
    let body = "    total += input;\n".repeat(10);
    fixture.write(
        "src/domain/handlers.js",
        &format!(
            "export const handlers = {{\n  bigProp: function (input) {{\n    let total = 0;\n{body}    return total;\n  }},\n  small: (x) => {{\n    return x;\n  }},\n}};\nexport function declared(input) {{\n  let total = 0;\n{body}  return total;\n}}\n"
        ),
    );
    fixture.write("src/infra/db.js", "export const db = 1;\n");
    let mut declared = contract("src/domain", &json!([]));
    declared["budgets"] = json!({"maxFunctionLoc": 8});
    write(&fixture, &declared);
    let report = verify(&fixture);
    assert_eq!(report["state"], "BLOCKED", "{report}");
    let mut measured = report["new"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["evidence"]["symbol"].as_str().unwrap().to_owned(),
                row["evidence"]["start_line"].as_u64().unwrap(),
                row["evidence"]["actual"].as_u64().unwrap(),
            )
        })
        .collect::<Vec<_>>();
    measured.sort();
    assert_eq!(
        measured,
        [
            ("bigProp".to_owned(), 2, 14),
            ("declared".to_owned(), 20, 14)
        ],
        "{report}"
    );
}
