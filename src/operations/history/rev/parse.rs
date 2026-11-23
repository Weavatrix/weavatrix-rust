//! Revision syntax, without touching a repository: `NAME` followed by any
//! number of `~N`, `^N` and `^{type}` steps, and the `A..B` range form.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::operations::history) enum Peel {
    /// `^{}`: follow tags until a non-tag object.
    Any,
    Commit,
    Tree,
    Blob,
    Tag,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::operations::history) enum Step {
    /// `^N`: the Nth parent; `^0` is the commit itself.
    Parent(usize),
    /// `~N`: N first-parent hops.
    Ancestor(usize),
    Peel(Peel),
}

/// Splits `A..B` into its two sides; an empty side is `HEAD`, as in Git.
/// `A...B` is refused rather than read as `A..B`, because it means a
/// different set of commits.
pub(in crate::operations) fn split_range(spec: &str) -> Result<Option<(String, String)>, String> {
    if spec.contains("...") {
        return Err(format!(
            "{spec:?} is a symmetric-difference range, which is not supported; pass base..head"
        ));
    }
    let Some((base, head)) = spec.split_once("..") else {
        return Ok(None);
    };
    if head.contains("..") {
        return Err(format!("{spec:?} holds more than one range operator"));
    }
    let side = |value: &str| {
        if value.is_empty() {
            "HEAD".to_owned()
        } else {
            value.to_owned()
        }
    };
    Ok(Some((side(base), side(head))))
}

/// The leading name and the navigation steps after it.
pub(in crate::operations::history) fn parse(spec: &str) -> Result<(&str, Vec<Step>), String> {
    if spec.is_empty() {
        return Err("the revision is empty".to_owned());
    }
    if spec.contains("@{") {
        return Err(format!(
            "{spec:?} reads the reflog, which is not supported; name a ref, a commit id or NAME~N"
        ));
    }
    if spec.contains(':') {
        return Err(format!(
            "{spec:?} uses REV:PATH or :/TEXT syntax, which is not supported; pass the path separately"
        ));
    }
    let split = spec.find(['~', '^']).unwrap_or(spec.len());
    let (name, mut rest) = spec.split_at(split);
    if name.is_empty() {
        return Err(format!(
            "{spec:?} has no starting revision; exclusions like ^REV are written base..head"
        ));
    }
    let name = if name == "@" { "HEAD" } else { name };
    let mut steps = Vec::new();
    while let Some(operator) = rest.chars().next() {
        rest = &rest[1..];
        if operator == '^' && rest.starts_with('{') {
            let close = rest
                .find('}')
                .ok_or_else(|| format!("{spec:?} has an unclosed ^{{"))?;
            steps.push(Step::Peel(peel(&rest[1..close], spec)?));
            rest = &rest[close + 1..];
            continue;
        }
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let count = if digits == 0 {
            1
        } else {
            rest[..digits]
                .parse::<usize>()
                .map_err(|_| format!("{spec:?} has a step count that is too large"))?
        };
        rest = &rest[digits..];
        steps.push(match operator {
            '~' => Step::Ancestor(count),
            '^' => Step::Parent(count),
            _ => return Err(format!("{spec:?} is not a supported revision")),
        });
        if let Some(next) = rest.chars().next()
            && next != '~'
            && next != '^'
        {
            return Err(format!(
                "{spec:?} is not a supported revision: unexpected {next:?} after {operator}"
            ));
        }
    }
    Ok((name, steps))
}

fn peel(kind: &str, spec: &str) -> Result<Peel, String> {
    match kind {
        "" => Ok(Peel::Any),
        "commit" => Ok(Peel::Commit),
        "tree" => Ok(Peel::Tree),
        "blob" => Ok(Peel::Blob),
        "tag" => Ok(Peel::Tag),
        _ => Err(format!(
            "{spec:?} peels to {kind:?}; supported are ^{{}}, ^{{commit}}, ^{{tree}}, ^{{blob}} and ^{{tag}}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::{Peel, Step, parse, split_range};

    #[test]
    fn parses_navigation_steps_in_order() {
        assert_eq!(parse("HEAD").unwrap(), ("HEAD", vec![]));
        assert_eq!(parse("@").unwrap(), ("HEAD", vec![]));
        assert_eq!(
            parse("HEAD~2^2~1").unwrap(),
            (
                "HEAD",
                vec![Step::Ancestor(2), Step::Parent(2), Step::Ancestor(1)]
            )
        );
        assert_eq!(
            parse("origin/main^^~").unwrap(),
            (
                "origin/main",
                vec![Step::Parent(1), Step::Parent(1), Step::Ancestor(1)]
            )
        );
        assert_eq!(
            parse("v2.17.5^{commit}^0").unwrap(),
            ("v2.17.5", vec![Step::Peel(Peel::Commit), Step::Parent(0)])
        );
        assert_eq!(parse("v1^{}").unwrap(), ("v1", vec![Step::Peel(Peel::Any)]));
    }

    #[test]
    fn refuses_unsupported_syntax_by_name() {
        for spec in [
            "",
            "^main",
            "HEAD@{1}",
            "HEAD:src/a.rs",
            "HEAD^!",
            "HEAD^{/fix}",
            "HEAD~x",
        ] {
            assert!(parse(spec).is_err(), "{spec}");
        }
    }

    #[test]
    fn splits_ranges_and_refuses_symmetric_difference() {
        assert_eq!(split_range("main").unwrap(), None);
        assert_eq!(
            split_range("origin/main..HEAD").unwrap(),
            Some(("origin/main".to_owned(), "HEAD".to_owned()))
        );
        assert_eq!(
            split_range("v1..").unwrap(),
            Some(("v1".to_owned(), "HEAD".to_owned()))
        );
        assert!(split_range("a...b").is_err());
        assert!(split_range("a..b..c").is_err());
    }
}
