use blazingly_json::Value;

pub(super) struct Scenario {
    pub event: Option<String>,
    pub branch: Option<String>,
    /// The pushed tag. A push is to one ref, so `tag` and `branch` never
    /// both hold a value.
    pub tag: Option<String>,
    pub changed_files: Option<Vec<String>>,
}

impl Scenario {
    pub fn parse(args: &Value) -> Result<Self, String> {
        let Some(value) = args.get("scenario") else {
            return Ok(Self::empty());
        };
        if value.is_null() {
            return Ok(Self::empty());
        }
        let object = value
            .as_object()
            .ok_or_else(|| "scenario must be an object".to_owned())?;
        for key in object.keys() {
            if !matches!(key.as_str(), "event" | "branch" | "tag" | "changed_files") {
                return Err(format!("unsupported scenario field {key}"));
            }
        }
        let string = |key: &str| -> Result<Option<String>, String> {
            match object.get(key) {
                Some(value) => value
                    .as_str()
                    .map(|value| Some(value.to_owned()))
                    .ok_or_else(|| format!("scenario.{key} must be a string")),
                None => Ok(None),
            }
        };
        let changed_files = match object.get("changed_files") {
            Some(Value::Array(values)) => Some(
                values
                    .iter()
                    .map(|value| {
                        value
                            .as_str()
                            .ok_or_else(|| "scenario.changed_files must contain paths".to_owned())
                            .and_then(repository_path)
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            Some(_) => return Err("scenario.changed_files must be an array".to_owned()),
            None => None,
        };
        let event = string("event")?
            .map(|event| event_name(&event))
            .transpose()?;
        let (branch, tag) = pushed_ref(string("branch")?, string("tag")?)?;
        if tag.is_some() && event.as_deref() != Some("push") {
            return Err("scenario.tag applies only to event push".to_owned());
        }
        Ok(Self {
            event,
            branch,
            tag,
            changed_files,
        })
    }

    fn empty() -> Self {
        Self {
            event: None,
            branch: None,
            tag: None,
            changed_files: None,
        }
    }
}

/// The branch or tag a scenario names. `refs/heads/` is dropped from a
/// branch, a `refs/tags/` branch is the tag it names, and naming both a
/// branch and a tag is an error because a push updates one ref.
fn pushed_ref(
    branch: Option<String>,
    tag: Option<String>,
) -> Result<(Option<String>, Option<String>), String> {
    let short = |name: String, prefix: &str| name.strip_prefix(prefix).map(str::to_owned);
    let (branch, tag) = match (branch, tag) {
        (Some(branch), None) if branch.starts_with("refs/tags/") => {
            (None, short(branch, "refs/tags/"))
        }
        (Some(_), Some(_)) => {
            return Err(
                "scenario.branch and scenario.tag cannot both be set; a push updates one ref"
                    .to_owned(),
            );
        }
        (branch, tag) => (
            branch.map(|name| short(name.clone(), "refs/heads/").unwrap_or(name)),
            tag.map(|name| short(name.clone(), "refs/tags/").unwrap_or(name)),
        ),
    };
    if branch.as_deref() == Some("") || tag.as_deref() == Some("") {
        return Err("scenario.branch and scenario.tag must not be empty".to_owned());
    }
    Ok((branch, tag))
}

/// GitHub Actions event names a workflow `on:` key can hold.
const EVENTS: &[&str] = &[
    "branch_protection_rule",
    "check_run",
    "check_suite",
    "create",
    "delete",
    "deployment",
    "deployment_status",
    "discussion",
    "discussion_comment",
    "fork",
    "gollum",
    "image_version",
    "issue_comment",
    "issues",
    "label",
    "merge_group",
    "milestone",
    "page_build",
    "project",
    "project_card",
    "project_column",
    "public",
    "pull_request",
    "pull_request_review",
    "pull_request_review_comment",
    "pull_request_target",
    "push",
    "registry_package",
    "release",
    "repository_dispatch",
    "schedule",
    "status",
    "watch",
    "workflow_call",
    "workflow_dispatch",
    "workflow_run",
];

/// Event names are lower case in a workflow; any spelling of a real event
/// is accepted, and anything else is an error rather than a silent miss.
fn event_name(event: &str) -> Result<String, String> {
    let lower = event.trim().to_ascii_lowercase();
    if EVENTS.contains(&lower.as_str()) {
        Ok(lower)
    } else {
        Err(format!(
            "scenario.event must be a GitHub Actions event name such as push or pull_request; got {event}"
        ))
    }
}

/// A changed path as path filters see it: repository-relative with `/`
/// separators and no leading `./`. An empty, absolute or escaping path
/// names nothing a filter could match, so it is an error.
fn repository_path(raw: &str) -> Result<String, String> {
    let mut path = raw.trim().replace('\\', "/");
    while let Some(rest) = path.strip_prefix("./") {
        path = rest.to_owned();
    }
    let bytes = path.as_bytes();
    let absolute = path.starts_with('/')
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':');
    if path.is_empty() || absolute || path.split('/').any(|part| part == "..") {
        return Err(format!(
            "scenario.changed_files entries must be repository-relative paths; got {raw:?}"
        ));
    }
    Ok(path)
}
