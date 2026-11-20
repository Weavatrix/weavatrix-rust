//! Line ranges of the callable bodies in one source text, found without a parser.

const MAX_FRAGMENT_LINES: usize = 400;

pub(super) fn whole_range(text: &str) -> Vec<(usize, usize)> {
    let lines = text.lines().count();
    if (2..=MAX_FRAGMENT_LINES).contains(&lines) {
        vec![(0, lines - 1)]
    } else {
        Vec::new()
    }
}

pub(super) fn python_ranges(text: &str) -> Vec<(usize, usize)> {
    let lines = text.lines().collect::<Vec<_>>();
    let mut ranges = Vec::new();
    for (start, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with("def ") && !trimmed.starts_with("async def ") {
            continue;
        }
        let indentation = line.len() - trimmed.len();
        let mut end = start;
        for (index, candidate) in lines.iter().enumerate().skip(start + 1) {
            if candidate.trim().is_empty() {
                continue;
            }
            if candidate.len() - candidate.trim_start().len() <= indentation {
                break;
            }
            end = index;
            if end - start + 1 >= MAX_FRAGMENT_LINES {
                break;
            }
        }
        if end.saturating_sub(start) + 1 >= 3 {
            ranges.push((start, end));
        }
    }
    ranges
}

pub(super) fn brace_ranges(text: &str) -> Vec<(usize, usize)> {
    let lines = text.lines().collect::<Vec<_>>();
    let mut ranges = Vec::new();
    let mut depth = 0_i32;
    let mut active = None::<(usize, i32)>;
    for (index, line) in lines.iter().enumerate() {
        let cleaned = strip_noise(line);
        let opens =
            i32::try_from(cleaned.bytes().filter(|byte| *byte == b'{').count()).unwrap_or(i32::MAX);
        let closes =
            i32::try_from(cleaned.bytes().filter(|byte| *byte == b'}').count()).unwrap_or(i32::MAX);
        if active.is_none() && depth <= 1 && opens > closes && looks_callable(&cleaned) {
            active = Some((index, depth));
        }
        depth += opens - closes;
        if let Some((start, parent)) = active {
            let span = index - start + 1;
            if depth <= parent || span >= MAX_FRAGMENT_LINES {
                if span >= 3 {
                    ranges.push((start, index));
                }
                active = None;
            }
        }
    }
    ranges
}

fn looks_callable(line: &str) -> bool {
    let trimmed = line.trim_start();
    if [
        "catch ", "catch(", "else", "for ", "for(", "if ", "if(", "match ", "switch ", "switch(",
        "try ", "while ", "while(",
    ]
    .iter()
    .any(|prefix| trimmed.starts_with(prefix))
    {
        return false;
    }
    trimmed.contains('(')
        || trimmed.contains("fn ")
        || trimmed.contains("func ")
        || trimmed.contains("function ")
}

fn strip_noise(line: &str) -> String {
    let mut output = String::new();
    let mut quote = None;
    let mut escaped = false;
    let mut chars = line.chars().peekable();
    while let Some(character) = chars.next() {
        if quote.is_none() && (character == '#' || (character == '/' && chars.peek() == Some(&'/')))
        {
            break;
        }
        if escaped {
            escaped = false;
            continue;
        }
        if character == '\\' && quote.is_some() {
            escaped = true;
            continue;
        }
        if matches!(character, '"' | '\'' | '`') {
            if quote == Some(character) {
                quote = None;
            } else if quote.is_none() {
                quote = Some(character);
            }
            continue;
        }
        if quote.is_none() {
            output.push(character);
        }
    }
    output
}
