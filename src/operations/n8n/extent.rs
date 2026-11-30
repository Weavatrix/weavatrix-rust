//! Where one JSON object sits inside an n8n export, found by walking the text
//! the way the language adapter does: strings are skipped whole, so braces
//! inside a code string never count.

/// The byte offset of the 1-based `line` and `column` (counted in characters).
pub(super) fn offset_of(raw: &str, line: u32, column: u32) -> Option<usize> {
    let skipped = usize::try_from(line.checked_sub(1)?).ok()?;
    let start = raw
        .split_inclusive('\n')
        .take(skipped)
        .map(str::len)
        .sum::<usize>();
    let tail = raw.get(start..)?;
    let within = usize::try_from(column.checked_sub(1)?).ok()?;
    let inside = tail
        .char_indices()
        .map(|(index, _)| index)
        .chain(std::iter::once(tail.len()))
        .nth(within)?;
    Some(start + inside)
}

/// The object that holds the string starting at `offset`: its `{` and the
/// offset just past its matching `}`. `None` when no string starts there or
/// the string is not a member of an object.
pub(super) fn object_around(raw: &str, offset: usize) -> Option<(usize, usize)> {
    let bytes = raw.as_bytes();
    if bytes.get(offset) != Some(&b'"') {
        return None;
    }
    let mut open = Vec::new();
    let mut at = 0;
    while at < offset {
        match bytes[at] {
            b'"' => at = past_string(bytes, at),
            b'{' | b'[' => {
                open.push((bytes[at], at));
                at += 1;
            }
            b'}' | b']' => {
                open.pop();
                at += 1;
            }
            _ => at += 1,
        }
    }
    let &(kind, start) = open.last()?;
    (kind == b'{' && at == offset).then_some(())?;
    Some((start, past_container(bytes, start)?))
}

/// The document object when the export is a single workflow.
pub(super) fn root_object(raw: &str) -> Option<(usize, usize)> {
    let bytes = raw.as_bytes();
    let start = bytes.iter().position(|byte| !byte.is_ascii_whitespace())?;
    (bytes[start] == b'{').then_some(())?;
    Some((start, past_container(bytes, start)?))
}

/// The offset just past the string whose opening quote is at `at`.
pub(super) fn past_string(bytes: &[u8], at: usize) -> usize {
    let mut index = at + 1;
    while let Some(&byte) = bytes.get(index) {
        match byte {
            b'\\' => index += 2,
            b'"' => return index + 1,
            _ => index += 1,
        }
    }
    bytes.len()
}

/// The offset just past the container opened at `start`.
pub(super) fn past_container(bytes: &[u8], start: usize) -> Option<usize> {
    let mut depth = 0_usize;
    let mut at = start;
    while at < bytes.len() {
        match bytes[at] {
            b'"' => {
                at = past_string(bytes, at);
                continue;
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{object_around, offset_of, root_object};

    #[test]
    fn braces_inside_strings_do_not_end_the_object() {
        let raw = "{\"nodes\": [\r\n  {\"parameters\": {\"jsCode\": \"if (a) { b(\\\"}\\\"); }\"},\r\n \"name\": \"A\"},\r\n {\"name\": \"B\"}]}";
        let at = offset_of(raw, 3, 2).unwrap();
        let (start, end) = object_around(raw, at).unwrap();
        assert!(raw[start..end].starts_with("{\"parameters\""));
        assert!(raw[start..end].ends_with("\"name\": \"A\"}"));
        assert_eq!(object_around(raw, at + 1), None);
        assert_eq!(root_object(raw).map(|(_, end)| end), Some(raw.len()));
    }
}
