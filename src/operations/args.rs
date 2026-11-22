use blazingly_json::Value;

fn arg_value<'value, T>(
    args: &'value Value,
    key: &str,
    expected: &str,
    extract: impl FnOnce(&'value Value) -> Option<T>,
) -> Result<T, String> {
    args.get(key)
        .and_then(extract)
        .ok_or_else(|| format!("{key} must be {expected}"))
}

pub(crate) fn arg_str<'value>(args: &'value Value, key: &str) -> Result<&'value str, String> {
    arg_value(args, key, "a string", Value::as_str)
}

pub(crate) fn arg_u64(args: &Value, key: &str) -> Result<u64, String> {
    arg_value(args, key, "a non-negative integer", Value::as_u64)
}

#[cfg(any(feature = "semantic", feature = "vector"))]
pub(crate) fn arg_bool(args: &Value, key: &str) -> Result<bool, String> {
    arg_value(args, key, "a boolean", Value::as_bool)
}

pub(crate) fn optional_str<'value>(
    args: &'value Value,
    key: &str,
) -> Result<Option<&'value str>, String> {
    args.get(key)
        .map(|value| {
            value
                .as_str()
                .ok_or_else(|| format!("{key} must be a string"))
        })
        .transpose()
}

pub(crate) fn optional_u64(args: &Value, key: &str) -> Result<Option<u64>, String> {
    args.get(key)
        .map(|value| {
            value
                .as_u64()
                .ok_or_else(|| format!("{key} must be a non-negative integer"))
        })
        .transpose()
}

pub(crate) fn optional_bool(args: &Value, key: &str) -> Result<Option<bool>, String> {
    args.get(key)
        .map(|value| {
            value
                .as_bool()
                .ok_or_else(|| format!("{key} must be a boolean"))
        })
        .transpose()
}

/// `top_n` for a ranked list: at least 1, `default` when omitted. Zero would
/// answer an empty list that reads like "nothing ranks".
pub(crate) fn top_n(args: &Value, default: usize) -> Result<usize, String> {
    match optional_u64(args, "top_n")? {
        None => Ok(default),
        Some(0) => Err("top_n must be at least 1".to_owned()),
        Some(value) => Ok(usize::try_from(value).unwrap_or(usize::MAX)),
    }
}

/// A caller path as a repository-relative, forward-slash path: backslashes,
/// a leading `./`, and an absolute path inside `root` are normalized. A path
/// that leaves the repository is an error naming `field`.
pub(crate) fn repository_path(
    root: &std::path::Path,
    field: &str,
    raw: &str,
) -> Result<String, String> {
    let same = |left: &str, right: &str| {
        if cfg!(windows) {
            left.eq_ignore_ascii_case(right)
        } else {
            left == right
        }
    };
    let mut path = raw.trim().replace('\\', "/");
    if let Some(rest) = path.strip_prefix("//?/") {
        path = rest.to_owned();
    }
    let root_text = root.to_string_lossy().replace('\\', "/");
    let root_text = root_text.trim_start_matches("//?/").trim_end_matches('/');
    let inside = path
        .get(..root_text.len())
        .is_some_and(|head| same(head, root_text))
        && matches!(path.as_bytes().get(root_text.len()), None | Some(b'/'));
    if inside {
        path = path[root_text.len()..].trim_start_matches('/').to_owned();
        if path.is_empty() {
            return Err(format!(
                "{field} {raw:?} names the repository root, not a file"
            ));
        }
    }
    while let Some(rest) = path.strip_prefix("./") {
        path = rest.to_owned();
    }
    let path = path.trim_end_matches('/').to_owned();
    let absolute = path.starts_with('/') || path.as_bytes().get(1) == Some(&b':');
    if absolute || path.split('/').any(|part| part == "..") {
        return Err(format!(
            "{field} {raw:?} is not a path inside the repository root {root_text}"
        ));
    }
    if path.is_empty() {
        return Err(format!("{field} {raw:?} names no file"));
    }
    Ok(path)
}

pub(crate) fn require_graph_precision(args: &Value) -> Result<(), String> {
    let Some(precision) = optional_str(args, "precision")? else {
        return Ok(());
    };
    if precision == "graph" {
        return Ok(());
    }
    Err(format!(
        "precision '{precision}' is unsupported; this operation supports only 'graph' bounded static precision"
    ))
}

#[cfg(any(feature = "semantic", feature = "vector"))]
pub(super) fn vector_values(value: &Value, array_error: &str) -> Result<Vec<f32>, String> {
    value
        .as_array()
        .ok_or_else(|| array_error.to_owned())?
        .iter()
        .map(|value| {
            let value = value
                .as_f64()
                .filter(|value| value.is_finite())
                .ok_or_else(|| "vector value must be finite".to_owned())?;
            if !(f64::from(f32::MIN)..=f64::from(f32::MAX)).contains(&value) {
                return Err("vector value is outside finite f32 range".to_owned());
            }
            value
                .to_string()
                .parse::<f32>()
                .map_err(|error| format!("invalid vector value: {error}"))
        })
        .collect()
}
