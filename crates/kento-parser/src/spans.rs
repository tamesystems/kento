//! Lightweight, panic-free JSON key-path span indexer.
//!
//! Scans raw JSON text and records exact 1-based `(line, column, end_line, end_column)`
//! spans for every nested object key path (e.g. `"color.button.primary.background"`).

use kento_core::SourceSpan;
use std::collections::BTreeMap;

/// Maximum container nesting tracked while indexing spans.
const MAX_SCAN_DEPTH: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Container {
    Object { expect_key: bool, after_colon: bool },
    Array,
}

/// Indexes every object key path in a JSON document to its 1-based [`SourceSpan`].
///
/// Tolerates malformed or truncated JSON without panicking.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn index_json_key_spans(raw: &str) -> BTreeMap<String, SourceSpan> {
    let mut spans = BTreeMap::new();
    let mut scanner = Scanner::new(raw);
    let mut containers: Vec<Container> = Vec::new();
    let mut key_stack: Vec<String> = Vec::new();
    let mut pending_key: Option<(String, SourceSpan)> = None;

    while let Some(ch) = scanner.peek() {
        if ch.is_ascii_whitespace() {
            scanner.bump();
            continue;
        }

        match ch {
            '{' => {
                if let Some((key, span)) = pending_key.take()
                    && containers.len() < MAX_SCAN_DEPTH
                {
                    key_stack.push(key);
                    spans.insert(key_stack.join("."), span);
                }
                scanner.bump();
                if containers.len() < MAX_SCAN_DEPTH {
                    containers.push(Container::Object {
                        expect_key: true,
                        after_colon: false,
                    });
                }
            }
            '}' => {
                scanner.bump();
                pending_key = None;
                if let Some(Container::Object { .. }) = containers.pop()
                    && matches!(
                        containers.last(),
                        Some(Container::Object {
                            after_colon: true,
                            ..
                        })
                    )
                {
                    key_stack.pop();
                    if let Some(Container::Object {
                        expect_key,
                        after_colon,
                    }) = containers.last_mut()
                    {
                        *expect_key = false;
                        *after_colon = false;
                    }
                }
            }
            '[' => {
                if let Some((key, span)) = pending_key.take()
                    && containers.len() < MAX_SCAN_DEPTH
                {
                    key_stack.push(key);
                    spans.insert(key_stack.join("."), span);
                }
                scanner.bump();
                if containers.len() < MAX_SCAN_DEPTH {
                    containers.push(Container::Array);
                }
            }
            ']' => {
                scanner.bump();
                pending_key = None;
                if let Some(Container::Array) = containers.pop()
                    && matches!(
                        containers.last(),
                        Some(Container::Object {
                            after_colon: true,
                            ..
                        })
                    )
                {
                    key_stack.pop();
                    if let Some(Container::Object {
                        expect_key,
                        after_colon,
                    }) = containers.last_mut()
                    {
                        *expect_key = false;
                        *after_colon = false;
                    }
                }
            }
            ':' => {
                scanner.bump();
                if let Some(Container::Object {
                    expect_key,
                    after_colon,
                }) = containers.last_mut()
                {
                    *expect_key = false;
                    *after_colon = true;
                }
            }
            ',' => {
                scanner.bump();
                pending_key = None;
                if let Some(Container::Object {
                    expect_key,
                    after_colon,
                }) = containers.last_mut()
                {
                    *expect_key = true;
                    *after_colon = false;
                }
            }
            '"' => {
                let Some((decoded, span)) = scanner.read_string() else {
                    break;
                };
                if let Some(Container::Object {
                    expect_key,
                    after_colon,
                }) = containers.last_mut()
                {
                    if *expect_key {
                        pending_key = Some((decoded, span));
                        *expect_key = false;
                    } else if *after_colon {
                        if let Some((key, key_span)) = pending_key.take() {
                            let full = if key_stack.is_empty() {
                                key
                            } else {
                                format!("{}.{key}", key_stack.join("."))
                            };
                            spans.insert(full, key_span);
                        }
                        *after_colon = false;
                    }
                }
            }
            _ => {
                scanner.skip_primitive();
                if let Some(Container::Object { after_colon, .. }) = containers.last_mut()
                    && *after_colon
                {
                    if let Some((key, key_span)) = pending_key.take() {
                        let full = if key_stack.is_empty() {
                            key
                        } else {
                            format!("{}.{key}", key_stack.join("."))
                        };
                        spans.insert(full, key_span);
                    }
                    *after_colon = false;
                }
            }
        }
    }

    spans
}

struct Scanner<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
    line: usize,
    col: usize,
}

impl<'a> Scanner<'a> {
    fn new(raw: &'a str) -> Self {
        Self {
            chars: raw.chars().peekable(),
            line: 1,
            col: 1,
        }
    }

    fn peek(&mut self) -> Option<char> {
        self.chars.peek().copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.chars.next()?;
        if ch == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(ch)
    }

    fn read_string(&mut self) -> Option<(String, SourceSpan)> {
        let start_line = self.line;
        let start_col = self.col;
        if self.bump() != Some('"') {
            return None;
        }
        let mut out = String::new();
        while let Some(ch) = self.bump() {
            match ch {
                '"' => {
                    return Some((
                        out,
                        SourceSpan {
                            line: start_line,
                            column: start_col,
                            end_line: self.line,
                            end_column: self.col,
                        },
                    ));
                }
                '\\' => {
                    let esc = self.bump()?;
                    match esc {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{0008}'),
                        'f' => out.push('\u{000C}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let mut hex = String::with_capacity(4);
                            for _ in 0..4 {
                                if let Some(h) = self.bump() {
                                    hex.push(h);
                                }
                            }
                            if let Ok(code) = u32::from_str_radix(&hex, 16)
                                && let Some(c) = char::from_u32(code)
                            {
                                out.push(c);
                            }
                        }
                        other => out.push(other),
                    }
                }
                other => out.push(other),
            }
        }
        None
    }

    fn skip_primitive(&mut self) {
        while let Some(ch) = self.peek() {
            if ch.is_ascii_whitespace() || matches!(ch, ',' | '}' | ']' | ':' | '"' | '{' | '[') {
                break;
            }
            self.bump();
        }
    }
}
