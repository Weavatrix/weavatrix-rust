//! Whether a workflow's `on:` filters let a scenario through, by GitHub's
//! rules. A push filter that lists only tags never runs for a branch push,
//! one that lists only branches never runs for a tag push, and with both
//! either list can match. Path filters are not evaluated for a tag push.
//! A pattern or combination this does not model leaves the answer unknown.

use super::super::workflow::{self, Job, Step, Workflow};
use super::output::condition_class;
use super::scenario::Scenario;
use yaml_rust2::Yaml;

/// Whether a step's checks apply in the scenario: the trigger first, then
/// the job and step `if:` conditions, then upstream `needs`.
pub(super) fn applicability(
    workflow: &Workflow,
    job: &Job,
    step: &Step,
    scenario: &Scenario,
) -> &'static str {
    let trigger = trigger(workflow, scenario);
    if trigger != "TRIGGERED" {
        return trigger;
    }
    let conditions = [
        condition_class(job.condition.as_deref()),
        condition_class(step.condition.as_deref()),
    ];
    if conditions.contains(&"FALSE") {
        "SKIPPED"
    } else if conditions.contains(&"EXPRESSION") {
        "UNDETERMINED"
    } else if !job.needs.is_empty() {
        "UPSTREAM_UNKNOWN"
    } else {
        "APPLIES_LOCALLY"
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Match {
    Yes,
    No,
    Unknown,
}

pub(super) fn trigger(workflow: &Workflow, scenario: &Scenario) -> &'static str {
    let Some(event) = scenario.event.as_deref() else {
        return "EVENT_UNKNOWN";
    };
    if !workflow.triggers.iter().any(|trigger| trigger == event) {
        return "NOT_TRIGGERED";
    }
    let Some(config) = workflow.trigger_config.as_ref() else {
        return "UNDETERMINED";
    };
    let Some(filters) = workflow::key(config, event) else {
        return "TRIGGERED";
    };
    if workflow::key(filters, "types").is_some() {
        return "UNDETERMINED";
    }
    let outcome = match ref_filter(filters, event, scenario) {
        Match::Yes if scenario.tag.is_some() => Match::Yes,
        Match::Yes => path_filter(filters, scenario.changed_files.as_deref()),
        other => other,
    };
    match outcome {
        Match::Yes => "TRIGGERED",
        Match::No => "NOT_TRIGGERED",
        Match::Unknown => "UNDETERMINED",
    }
}

fn ref_filter(filters: &Yaml, event: &str, scenario: &Scenario) -> Match {
    let has = |name: &str| workflow::key(filters, name).is_some();
    let branch_filtered = has("branches") || has("branches-ignore");
    let tag_filtered = has("tags") || has("tags-ignore");
    let branch = scenario.branch.as_deref();
    if event != "push" {
        // Only push filters tags; a pull_request branch is the base branch.
        if tag_filtered {
            return Match::Unknown;
        }
        return listed(filters, ("branches", "branches-ignore"), branch);
    }
    match (scenario.tag.as_deref(), branch) {
        (Some(tag), _) if tag_filtered => listed(filters, ("tags", "tags-ignore"), Some(tag)),
        (Some(_), _) if branch_filtered => Match::No,
        (None, Some(branch)) if branch_filtered => {
            listed(filters, ("branches", "branches-ignore"), Some(branch))
        }
        (None, Some(_)) if tag_filtered => Match::No,
        (None, None) if branch_filtered || tag_filtered => Match::Unknown,
        _ => Match::Yes,
    }
}

/// An include list or an ignore list for one ref kind. GitHub rejects a
/// workflow that sets both for one event, so that stays unknown.
fn listed(filters: &Yaml, (include, ignore): (&str, &str), value: Option<&str>) -> Match {
    match (
        workflow::key(filters, include),
        workflow::key(filters, ignore),
    ) {
        (Some(_), Some(_)) => Match::Unknown,
        (Some(patterns), None) => matches(patterns, value, true),
        (None, Some(patterns)) => invert(matches(patterns, value, false)),
        (None, None) => Match::Yes,
    }
}

/// `paths` runs when any changed file matches; `paths-ignore` runs unless
/// every changed file is ignored.
fn path_filter(filters: &Yaml, files: Option<&[String]>) -> Match {
    let (patterns, ignore) = match (
        workflow::key(filters, "paths"),
        workflow::key(filters, "paths-ignore"),
    ) {
        (None, None) => return Match::Yes,
        (Some(_), Some(_)) => return Match::Unknown,
        (Some(patterns), None) => (patterns, false),
        (None, Some(patterns)) => (patterns, true),
    };
    let Some(files) = files else {
        return Match::Unknown;
    };
    let results = files.iter().map(|file| {
        let found = matches(patterns, Some(file), !ignore);
        if ignore { invert(found) } else { found }
    });
    results.fold(Match::No, |sum, next| match (sum, next) {
        (Match::Yes, _) | (_, Match::Yes) => Match::Yes,
        (Match::Unknown, _) | (_, Match::Unknown) => Match::Unknown,
        _ => Match::No,
    })
}

fn invert(found: Match) -> Match {
    match found {
        Match::Yes => Match::No,
        Match::No => Match::Yes,
        Match::Unknown => Match::Unknown,
    }
}

/// Patterns apply in order and the last one that matches decides, so a
/// `!pattern` excludes what an earlier pattern included.
fn matches(patterns: &Yaml, value: Option<&str>, negation: bool) -> Match {
    let Some(value) = value else {
        return Match::Unknown;
    };
    let list = match patterns {
        Yaml::Array(items) => items.iter().collect::<Vec<_>>(),
        single => vec![single],
    };
    let mut matched = false;
    for pattern in list {
        let Some(pattern) = workflow::scalar(pattern) else {
            return Match::Unknown;
        };
        let (negated, body) = pattern
            .strip_prefix('!')
            .map_or((false, pattern.as_str()), |body| (true, body));
        if negated && !negation {
            return Match::Unknown;
        }
        match glob(body, value) {
            None => return Match::Unknown,
            Some(true) => matched = !negated,
            Some(false) => {}
        }
    }
    if matched { Match::Yes } else { Match::No }
}

/// GitHub filter globs: `*` matches within one `/` segment, `**` across
/// segments, and `**/` also matches no directory at all. `?`, `+`, `[]`
/// and `\` escapes are not modelled and leave the match unknown.
fn glob(pattern: &str, value: &str) -> Option<bool> {
    if pattern.contains(['?', '+', '[', ']', '\\']) || pattern.matches('*').count() > 8 {
        return None;
    }
    Some(glob_bytes(pattern.as_bytes(), value.as_bytes()))
}

fn glob_bytes(pattern: &[u8], value: &[u8]) -> bool {
    let Some((&first, rest)) = pattern.split_first() else {
        return value.is_empty();
    };
    if first != b'*' {
        return value.first() == Some(&first) && glob_bytes(rest, &value[1..]);
    }
    let deep = rest.first() == Some(&b'*');
    let rest = if deep { &rest[1..] } else { rest };
    if deep && rest.first() == Some(&b'/') && glob_bytes(&rest[1..], value) {
        return true;
    }
    for split in 0..=value.len() {
        if glob_bytes(rest, &value[split..]) {
            return true;
        }
        if !deep && value.get(split) == Some(&b'/') {
            return false;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::glob;

    #[test]
    fn globs_follow_github_filter_patterns() {
        assert_eq!(glob("v*", "v1.2.3"), Some(true));
        assert_eq!(glob("v*", "release-1"), Some(false));
        assert_eq!(glob("main", "main"), Some(true));
        assert_eq!(glob("releases/*", "releases/1.0"), Some(true));
        assert_eq!(glob("releases/*", "releases/1.0/hotfix"), Some(false));
        assert_eq!(glob("releases/**", "releases/1.0/hotfix"), Some(true));
        assert_eq!(glob("src/**", "src/a/b.rs"), Some(true));
        assert_eq!(glob("src/**", "docs/a.md"), Some(false));
        assert_eq!(glob("**.js", "a/b/c.js"), Some(true));
        assert_eq!(glob("*.js", "a/b.js"), Some(false));
        assert_eq!(glob("**/docs/**", "docs/a.md"), Some(true));
        assert_eq!(glob("**/docs/**", "x/docs/a.md"), Some(true));
        assert_eq!(glob("a/**/b", "a/b"), Some(true));
        assert_eq!(glob("v[12].*", "v1.0"), None);
        assert_eq!(glob("v?", "v1"), None);
    }
}
