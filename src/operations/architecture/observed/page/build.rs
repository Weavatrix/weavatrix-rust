//! Build-topology rows on a paged `architecture_inventory` answer.

use super::cap_named;
use blazingly_json::{Value, json};

pub(super) fn brief_runners(report: &mut Value) {
    let Some(rows) = report
        .pointer("/build_topology/runners")
        .and_then(Value::as_array)
        .cloned()
    else {
        return;
    };
    let rows = rows
        .iter()
        .map(|row| json!({"path": row["path"], "kind": row["kind"]}))
        .collect::<Vec<_>>();
    if let Some(slot) = report.pointer_mut("/build_topology/runners") {
        *slot = json!(rows);
    }
}

pub(super) fn slim_workspaces(report: &mut Value, max: usize) {
    let Some(workspaces) = report
        .pointer("/build_topology/workspaces")
        .and_then(Value::as_array)
        .cloned()
    else {
        return;
    };
    let workspaces = workspaces
        .into_iter()
        .map(|workspace| slim_workspace(workspace, max))
        .collect::<Vec<_>>();
    if let Some(slot) = report.pointer_mut("/build_topology/workspaces") {
        *slot = json!(workspaces);
    }
}

fn slim_workspace(mut workspace: Value, max: usize) -> Value {
    cap_named(&mut workspace, "default_members", max);
    cap_named(&mut workspace, "excluded_paths", max);
    let Some(members) = workspace.get("members").and_then(Value::as_array).cloned() else {
        return workspace;
    };
    let total = members.len();
    let members = members
        .into_iter()
        .take(max)
        .map(|member| slim_member(member, max))
        .collect::<Vec<_>>();
    if let Some(object) = workspace.as_object_mut() {
        object.insert("members".to_owned(), json!(members));
        if total > max {
            object.insert("members_total".to_owned(), json!(total));
            object.insert("members_truncated".to_owned(), json!(true));
        }
    }
    workspace
}

fn slim_member(mut member: Value, max: usize) -> Value {
    brief_list(&mut member, "dependencies", max, brief_dependency);
    brief_list(&mut member, "internal_dependencies", max, brief_dependency);
    brief_list(&mut member, "targets", max, brief_target);
    brief_list(&mut member, "modules", max, brief_module);
    cap_named(&mut member, "tasks", max);
    member
}

fn brief_list(member: &mut Value, key: &str, max: usize, brief: fn(&Value, usize) -> Value) {
    let Some(array) = member.get(key).and_then(Value::as_array) else {
        return;
    };
    let total = array.len();
    let kept = array
        .iter()
        .take(max)
        .map(|item| brief(item, max))
        .collect::<Vec<_>>();
    if let Some(object) = member.as_object_mut() {
        object.insert(key.to_owned(), json!(kept));
        if total > max {
            object.insert(format!("{key}_total"), json!(total));
            object.insert(format!("{key}_truncated"), json!(true));
        }
    }
}

fn brief_dependency(dependency: &Value, _max: usize) -> Value {
    json!({
        "name": dependency["name"],
        "scope": dependency["scope"],
        "resolution": dependency["resolution"]
    })
}

fn brief_target(target: &Value, _max: usize) -> Value {
    json!({
        "kind": target["kind"],
        "name": target["name"],
        "path": target["path"],
        "implicit": target["implicit"]
    })
}

fn brief_module(module: &Value, max: usize) -> Value {
    let total = module["source_files"].as_array().map_or(0, Vec::len);
    let files = module["source_files"]
        .as_array()
        .map(|items| items.iter().take(max).cloned().collect::<Vec<_>>());
    json!({
        "name": module["name"],
        "path": module["path"],
        "source_files": files,
        "source_files_total": total,
        "source_files_truncated": total > max
    })
}
