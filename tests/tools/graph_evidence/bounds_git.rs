//! Bounded defaults of the change, build, and architecture answers: every
//! capped list states its total, and the full form stays one argument away.

use crate::support::GitFixture;
use blazingly_json::{Value, json};
use weavatrix_rust::{Weavatrix, tools};

fn call(engine: &mut Weavatrix, name: &str, args: Value) -> Value {
    tools::call(engine, name, args).unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// Thirty functions; the edit changes eight bodies and moves the rest down.
fn many_functions(edited: bool) -> String {
    let header = if edited { "// moved\n" } else { "" };
    let functions = (0..30).map(|index| {
        let value = if edited && index < 8 {
            index + 100
        } else {
            index
        };
        format!("export function f{index}() {{ return {value}; }}\n")
    });
    std::iter::once(header.to_owned())
        .chain(functions)
        .collect()
}

#[cfg(feature = "git")]
#[test]
fn change_impact_lists_walked_edits_first_and_counts_every_change() {
    let fixture = GitFixture::new();
    fixture.write("src/lib.js", &many_functions(false));
    fixture.commit("baseline");
    fixture.write("src/lib.js", &many_functions(true));
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = call(
        &mut engine,
        "change_impact",
        json!({"base_ref": "HEAD", "max_changed_symbols": 5}),
    );
    let listed = report["changed_symbols"].as_array().unwrap();
    assert_eq!(listed.len(), 5, "{report}");
    assert!(
        listed
            .iter()
            .all(|row| row["change"] != "line_shift" && row["change"] != "doc_only"),
        "{report}"
    );
    let total = report["changed_symbols_total"].as_u64().unwrap();
    let counted = report["change_counts"]
        .as_object()
        .unwrap()
        .values()
        .filter_map(Value::as_u64)
        .sum::<u64>();
    assert_eq!(total, counted, "{report}");
    assert!(
        report["change_counts"]["body"].as_u64().unwrap() >= 8,
        "{report}"
    );
    assert!(report["change_counts"]["line_shift"].as_u64().unwrap() > 0);
    assert_eq!(report["changed_symbols_truncated"], true);
    assert_eq!(report["changed_files_total"], 1);
    for witness in report["impact_witnesses"].as_array().unwrap() {
        assert!(witness.get("node").is_none() && witness["node_id"].is_string());
    }

    let shifts = call(
        &mut engine,
        "change_impact",
        json!({"base_ref": "HEAD", "include_line_shifts": true, "max_changed_symbols": 500}),
    );
    assert_eq!(
        shifts["changed_symbols"].as_array().unwrap().len() as u64,
        total,
        "{shifts}"
    );
    assert_eq!(shifts["changed_symbols_truncated"], false);
}

#[cfg(feature = "git")]
#[test]
fn verified_change_summarizes_heavy_sections_and_full_detail_restores_them() {
    let fixture = GitFixture::new();
    fixture.write("src/lib.js", &many_functions(false));
    fixture.commit("baseline");
    fixture.write("src/lib.js", &many_functions(true));
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let args = json!({"task": "edit functions", "phase": "verify", "base_ref": "HEAD"});
    let summary = call(&mut engine, "verified_change", args.clone());
    assert_eq!(summary["detail"]["mode"], "summary", "{summary}");
    assert!(summary["duplicates"].get("report").is_none(), "{summary}");
    assert!(
        summary["duplicates"]["families_total"].is_u64(),
        "{summary}"
    );
    assert!(summary["changeImpact"].get("impact_witnesses").is_none());
    assert!(summary["changeImpact"]["changed_symbols_total"].is_u64());
    let mut full_args = args.clone();
    full_args["detail"] = json!("full");
    let full = call(&mut engine, "verified_change", full_args);
    assert_eq!(full["detail"]["mode"], "full");
    assert!(full["duplicates"].get("report").is_some(), "{full}");
    assert_eq!(summary["verdict"], full["verdict"]);
    assert_eq!(summary["blockers"], full["blockers"]);
    let mut one = args;
    one["sections"] = json!(["duplicates"]);
    let picked = call(&mut engine, "verified_change", one.clone());
    assert!(picked["duplicates"].get("report").is_some(), "{picked}");
    assert!(picked["changeImpact"].get("impact_witnesses").is_none());
    one["sections"] = json!(["everything"]);
    assert!(tools::call(&mut engine, "verified_change", one).is_err());
}

#[cfg(feature = "git")]
#[test]
fn verified_change_blocks_a_new_finding_with_a_witness_and_reviews_inherited_findings() {
    let fixture = GitFixture::new();
    fixture.write("src/old.js", "export function old() { try {} catch {} }\n");
    fixture.write("src/current.js", "export const current = 0;\n");
    fixture.commit("baseline");
    fixture.write("src/current.js", "export const current = 1;\n");
    fixture.commit("selected change");
    fixture.write(
        "src/current.js",
        "export const current = 2;\nfetch('/data');\n",
    );
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let scoped = call(
        &mut engine,
        "verified_change",
        json!({
            "task": "verify the committed change", "phase": "verify", "base_ref": "HEAD~1", "head_ref": "HEAD",
            "duplicate_ratchet": false,
        }),
    );
    assert_eq!(scoped["verdict"], "REVIEW", "{scoped}");
    assert_eq!(scoped["audit"]["debt"]["counts"]["new"], 0, "{scoped}");
    assert!(
        scoped["blockers"].as_array().unwrap().is_empty(),
        "{scoped}"
    );
    let worktree = call(
        &mut engine,
        "verified_change",
        json!({
            "task": "verify the worktree", "phase": "verify", "duplicate_ratchet": false,
        }),
    );
    assert_eq!(worktree["verdict"], "BLOCKED", "{worktree}");
    assert_eq!(
        worktree["blocker_evidence"][0]["findings"][0]["rule"], "runtime.floating_promise",
        "{worktree}"
    );
    assert_eq!(
        worktree["blocker_evidence"][0]["findings"][0]["file"], "src/current.js",
        "{worktree}"
    );
    assert_eq!(
        worktree["blocker_evidence"][0]["findings"][0]["line"], 2,
        "{worktree}"
    );
    assert!(
        worktree["audit"]["debt"].get("findings").is_none(),
        "{worktree}"
    );
}

#[cfg(feature = "git")]
#[test]
fn a_plan_summary_groups_contract_files_and_leaves_planned_stubs_unnamed() {
    let fixture = GitFixture::new();
    fixture.write(
        ".weavatrix/architecture.json",
        r#"{"architectureContractV":1,
            "components":[{"id":"core","name":"core","paths":["core"]},
                          {"id":"web","name":"web","paths":["web"]}],
            "dependencyRules":[{"id":"core-is-inward","action":"forbid",
                                "from":["core"],"to":["web"],"kinds":["imports"]}]}"#,
    );
    let files = [
        "core/a.js",
        "core/b.js",
        "core/c.js",
        "core/d.js",
        "web/e.js",
        "web/f.js",
        "web/g.js",
    ];
    for file in files {
        fixture.write(file, "export const value = 1;\n");
    }
    fixture.commit("baseline");
    for file in files {
        fixture.write(file, "export const value = 2;\n");
    }
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let args = json!({"task": "bump values", "base_ref": "HEAD"});
    let plan = call(&mut engine, "verified_change", args.clone());
    let evidence = &plan["architecture"]["evidence"];
    assert_eq!(evidence["files_total"], 7, "{plan}");
    assert_eq!(evidence["files"].as_array().unwrap().len(), 5);
    assert_eq!(evidence["files_truncated"], true);
    assert!(evidence["files"][0].get("rules").is_none(), "{evidence}");
    let groups = evidence["components"].as_array().unwrap();
    let grouped = groups
        .iter()
        .filter_map(|group| group["files_total"].as_u64())
        .sum::<u64>();
    assert_eq!(grouped, 7, "{evidence}");
    let core = groups
        .iter()
        .find(|group| group["component"] == "core")
        .unwrap();
    assert_eq!(core["rule_ids"], json!(["core-is-inward"]), "{evidence}");
    let summarized = plan["detail"]["summarized"].as_array().unwrap();
    assert!(summarized.iter().any(|name| name == "architecture"));
    for stub in ["audit", "duplicates", "graphBaseline"] {
        assert!(summarized.iter().all(|name| name != stub), "{plan}");
    }

    let mut full_args = args;
    full_args["sections"] = json!(["architecture"]);
    let full = call(&mut engine, "verified_change", full_args);
    let rows = full["architecture"]["evidence"]["files"]
        .as_array()
        .unwrap();
    assert_eq!(rows.len(), 7, "{full}");
    assert!(rows.iter().all(|row| row["rules"].is_array()));
}

#[test]
fn build_graph_ids_are_short_and_internal_dependencies_are_capped() {
    let fixture = GitFixture::new();
    let dependencies = (0..12)
        .map(|index| format!("\"dep{index}\":\"1.0.0\""))
        .collect::<Vec<_>>()
        .join(",");
    fixture.write(
        "package.json",
        &format!("{{\"name\":\"app\",\"dependencies\":{{{dependencies}}}}}"),
    );
    fixture.write("src/app.js", "export const app = 1;\n");
    let mut engine = Weavatrix::open(&fixture.root).unwrap();
    let report = call(&mut engine, "build_graph", json!({"max_members": 1}));
    let member = &report["workspaces"][0]["members"][0];
    // member:<64-bit root digest>.<hex ecosystem>.<hex manifest>, not the
    // absolute root spelled out in hex.
    let id = member["id"].as_str().unwrap();
    let digest = id
        .strip_prefix("member:")
        .and_then(|rest| rest.split('.').next())
        .unwrap();
    assert_eq!(digest.len(), 16, "{id}");
    assert!(id.len() < 80, "{id}");
    for key in ["dependencies", "internal_dependencies"] {
        let rows = member[key].as_array().unwrap().len() as u64;
        let total = member[format!("{key}_total").as_str()].as_u64().unwrap();
        assert!(rows <= 8 && rows <= total, "{member}");
        assert_eq!(
            member[format!("{key}_truncated").as_str()],
            total > rows,
            "{member}"
        );
    }
    assert_eq!(report["dependencies_truncated"], true, "{report}");
    assert_eq!(report["status"], "INCOMPLETE");
}
