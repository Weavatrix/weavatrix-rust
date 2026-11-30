use super::code_span;

/// The argument list of one call and the object literal it passes, if any.
pub(super) struct CallArgs<'a> {
    /// The object literal passed as a top-level argument: text, start, end.
    pub object: Option<(&'a str, usize, usize)>,
    /// Offset just past the closing parenthesis, or the end of the file when
    /// the call is never closed.
    pub close: usize,
}

/// Reads the arguments of the call whose callee ends at `callee_end`.
///
/// Only an object literal that is itself a top-level argument of this call
/// counts. A call passing a variable (`writeContract(wallet, request)`) has
/// no object: the next call's object further down the file is not its own.
#[must_use]
pub(super) fn call_args<'a>(raw: &'a str, callee_end: usize, code: &[bool]) -> CallArgs<'a> {
    let bytes = raw.as_bytes();
    let Some(open) = (callee_end..bytes.len())
        .find(|index| code_span::at(code, *index) && bytes[*index] == b'(')
    else {
        return CallArgs {
            object: None,
            close: callee_end,
        };
    };
    let mut depth = 0_i32;
    let mut arg_start = true;
    let mut index = open + 1;
    while index < bytes.len() {
        let byte = bytes[index];
        if !code_span::at(code, index) {
            arg_start &= !matches!(byte, b'\'' | b'"' | b'`');
            index += 1;
            continue;
        }
        if byte == b'{' && depth == 0 && arg_start {
            let end = brace_end(raw, index, code);
            return CallArgs {
                object: end.map(|end| (&raw[index..end], index, end)),
                close: close_after(raw, end.unwrap_or(raw.len()), code),
            };
        }
        match byte {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth < 0 {
                    return CallArgs {
                        object: None,
                        close: index + 1,
                    };
                }
            }
            b',' if depth == 0 => {
                arg_start = true;
                index += 1;
                continue;
            }
            _ => {}
        }
        if !byte.is_ascii_whitespace() {
            arg_start = false;
        }
        index += 1;
    }
    CallArgs {
        object: None,
        close: raw.len(),
    }
}

fn brace_end(raw: &str, open: usize, code: &[bool]) -> Option<usize> {
    let mut depth = 0_i32;
    for (index, byte) in raw.as_bytes().iter().enumerate().skip(open) {
        if !code_span::at(code, index) {
            continue;
        }
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn close_after(raw: &str, from: usize, code: &[bool]) -> usize {
    let mut depth = 0_i32;
    for (index, byte) in raw.as_bytes().iter().enumerate().skip(from) {
        if !code_span::at(code, index) {
            continue;
        }
        match byte {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth < 0 {
                    return index + 1;
                }
            }
            _ => {}
        }
    }
    raw.len()
}

#[cfg(test)]
mod tests {
    use super::call_args;
    use crate::language::web3::code_span;

    fn args(raw: &str, api: &str) -> (Option<String>, usize) {
        let code = code_span::mask(raw);
        let end = raw.find(api).unwrap() + api.len();
        let found = call_args(raw, end, &code);
        (
            found.object.map(|(text, _, _)| text.to_owned()),
            found.close,
        )
    }

    #[test]
    fn object_is_the_calls_own_argument() {
        let (object, close) = args("write(wallet, { a: [1, { b: 2 }] }); x", "write");
        assert_eq!(object.as_deref(), Some("{ a: [1, { b: 2 }] }"));
        assert_eq!(&"write(wallet, { a: [1, { b: 2 }] }); x"[close..], "; x");
    }

    #[test]
    fn a_variable_argument_does_not_borrow_the_next_calls_object() {
        let raw = "write(wallet, request.value);\nwrite(wallet, { a: 1 });";
        let (object, close) = args(raw, "write");
        assert_eq!(object, None);
        assert_eq!(&raw[close..], ";\nwrite(wallet, { a: 1 });");
    }

    #[test]
    fn strings_and_comments_do_not_hide_the_object() {
        let (object, _) = args("write(/* { no } */ { a: \"}\" })", "write");
        assert_eq!(object.as_deref(), Some("{ a: \"}\" }"));
    }
}
