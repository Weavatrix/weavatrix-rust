//! Functions assigned as object-literal properties.
//!
//! The script extractor emits no symbol for `key: function (...) {` or
//! `key: (...) => {`, so a handler map or a `module.exports = {...}` object
//! would hide its longest functions from `maxFunctionLoc`. These are found
//! from the source line that opens them; the body is then measured like
//! every other function.

/// Property name and 1-based line of every function-valued property whose
/// body opens on its own line.
pub(super) fn property_functions(source: &str) -> Vec<(String, u32)> {
    source
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let name = property_function(line)?;
            Some((name, u32::try_from(index + 1).unwrap_or(u32::MAX)))
        })
        .collect()
}

fn property_function(line: &str) -> Option<String> {
    let (key, rest) = property_key(line.trim_start())?;
    let rest = rest.trim_start().strip_prefix(':')?.trim_start();
    let rest = match rest.strip_prefix("async") {
        Some(after) if after.starts_with([' ', '\t', '(']) => after.trim_start(),
        _ => rest,
    };
    let body = if let Some(after) = rest.strip_prefix("function") {
        if !after.starts_with([' ', '\t', '(', '*']) {
            return None;
        }
        after
    } else {
        let arrow = rest.find("=>")?;
        let parameters = rest[..arrow].trim();
        let enclosed = parameters.starts_with('(') && parameters.ends_with(')');
        if !enclosed && !is_identifier(parameters) {
            return None;
        }
        &rest[arrow + 2..]
    };
    body.contains('{').then_some(key)
}

fn property_key(text: &str) -> Option<(String, &str)> {
    if let Some(quote) = text
        .chars()
        .next()
        .filter(|first| matches!(first, '\'' | '"'))
    {
        let end = text[1..].find(quote)? + 1;
        return Some((text[1..end].to_owned(), &text[end + 1..]));
    }
    let end = text
        .find(|character: char| {
            !(character.is_ascii_alphanumeric() || matches!(character, '_' | '$'))
        })
        .unwrap_or(text.len());
    let name = &text[..end];
    is_identifier(name).then(|| (name.to_owned(), &text[end..]))
}

fn is_identifier(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || matches!(first, '_' | '$'))
        && text
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '$'))
}

#[cfg(test)]
mod tests {
    use super::property_functions;

    #[test]
    fn function_valued_properties_are_found_and_other_colons_are_not() {
        let source = "export const handlers = {\n\
                      \x20 bigProp: function (input) {\n\
                      \x20 arrow: async (a, b) => {\n\
                      \x20 'quoted': value => {\n\
                      \x20 plain: 1,\n\
                      \x20 short: (x) => x + 1,\n\
                      \x20 label: for (;;) {\n\
                      };\n";
        assert_eq!(
            property_functions(source),
            [
                ("bigProp".to_owned(), 2),
                ("arrow".to_owned(), 3),
                ("quoted".to_owned(), 4)
            ]
        );
    }
}
