//! This module finds Go's `//` and `/* */` comments. Each `//` comment's text
//! matches what approvals saved earlier hold, except next to a tool line, so
//! approved comments do not look changed. Read the `GoRules::classify_node(node, source)`
//! and `GoRules::name_code_below(code, source)` functions to understand the module.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use tree_sitter::{Language, Node};

use super::conditions::{self, PartShape, is_plain_call, list_named_children};
use super::{LanguageRules, find_first_filled_line, format_if_old_is_formatted, line_comments};
use crate::shared::Error;
use crate::shared::comments::{BodyLines, CommentStyle, Definition, LongCondition, NameCheck};
use crate::shared::style_rules::Rule;

/// Words that mark a comment a Go linter reads, wherever they sit in it, in
/// any case.
const LINTER_MARKS: [&str; 3] = ["nolint", "#nosec", "lint:ignore"];

/// Lists the words that start a function `go test` runs, such as `TestTotal`.
const TEST_PREFIXES: [&str; 4] = ["Test", "Benchmark", "Fuzz", "Example"];

/// Starts a Go paragraph that gopls and pkg.go.dev read to mark code deprecated.
const DEPRECATED_NOTE: &str = "Deprecated:";

/// Matches a Go paragraph that Go's tools read, whose colon and length stay.
static DOC_NOTE_MARKER: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = format!(r"^(?:{}|BUG\([^)]*\):)", regex::escape(DEPRECATED_NOTE));
    Regex::new(&pattern).expect("the pattern is valid")
});

static GENERATED_MARKER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^// Code generated .* DO NOT EDIT\.$").expect("the pattern is valid")
});

pub struct GoRules;

impl LanguageRules for GoRules {
    fn grammar(&self) -> Language {
        tree_sitter_go::LANGUAGE.into()
    }

    fn name(&self) -> &'static str {
        "go"
    }

    fn classify_node(&self, node: Node, source: &str) -> Option<CommentStyle> {
        if node.kind() != "comment" {
            return None;
        }
        let text = &source[node.byte_range()];
        if text.starts_with("/*") {
            Some(CommentStyle::Block)
        } else if is_tool_line(text) {
            None
        } else {
            Some(CommentStyle::Line)
        }
    }

    fn name_comment(
        &self,
        _comment: Node,
        code_below: Option<Node>,
        source: &str,
    ) -> Option<String> {
        self.name_code_below(code_below?, source)
    }

    fn name_code_below(&self, code: Node, source: &str) -> Option<String> {
        let line = read_line_from(source, code.start_byte());
        if code.start_position().column == 0 {
            return name_top_level_line(code, line, source);
        }
        let word = find_declared_word(line)?;
        let declaration = find_top_level(code);
        let declaration_line = read_line_from(source, declaration.start_byte());
        match declaration.kind() {
            "function_declaration" | "method_declaration" => None,
            _ if find_block_keyword(declaration_line).is_some() => Some(word.to_string()),
            // A struct field or interface method takes its type's name.
            _ => {
                let outer = find_declared_word(declaration_line).unwrap_or("");
                Some(format!("{outer}.{word}"))
            }
        }
    }

    fn to_plain_words(&self, text: &str) -> String {
        line_comments::to_plain_words(text, "//")
    }

    fn to_paragraphs(&self, text: &str) -> Vec<String> {
        line_comments::to_paragraphs(text, "//")
    }

    fn lay_out_plain_words(&self, words: &str, old_text: &str) -> String {
        line_comments::lay_out_plain_words(words, old_text, "//")
    }

    /// Returns each function and method. A test, a getter with no arguments,
    /// `main`, `init` and a name that starts with `New` need no verb.
    fn list_definitions(&self, file: &Path, root: Node, source: &str) -> Vec<Definition> {
        let is_test_file = file.to_string_lossy().ends_with("_test.go");
        let mut cursor = root.walk();
        let mut definitions = Vec::new();
        for node in root.named_children(&mut cursor) {
            let (name, is_getter) = match node.kind() {
                "function_declaration" => match node.child_by_field_name("name") {
                    Some(name) => (source[name.byte_range()].to_owned(), false),
                    None => continue,
                },
                "method_declaration" => {
                    let Some(name) = name_method(node, source) else {
                        continue;
                    };
                    let takes_nothing = node
                        .child_by_field_name("parameters")
                        .is_some_and(|parameters| parameters.named_child_count() == 0);
                    (name, takes_nothing)
                }
                _ => continue,
            };
            let bare_name = name.rsplit('.').next().unwrap_or(&name);
            let is_test = is_test_file && is_test_name(bare_name);
            let needs_verb = !(is_test
                || is_getter
                || ["main", "init"].contains(&bare_name)
                || starts_with_word_new(bare_name));
            definitions.push(Definition {
                line: node.start_position().row + 1,
                name_check: if needs_verb {
                    NameCheck::WordCountAndVerb
                } else {
                    NameCheck::WordCount
                },
                name,
                docstring: None,
                is_method: node.kind() == "method_declaration",
            });
        }
        definitions
    }

    fn list_long_conditions(&self, root: Node, source: &str) -> Vec<LongCondition> {
        conditions::list_long_conditions(root, source, find_condition, read_condition_part)
    }

    /// Returns the first line inside each function, method and struct.
    fn list_body_lines(&self, file: &Path, root: Node, source: &str) -> Vec<BodyLines> {
        let is_test_file = file.to_string_lossy().ends_with("_test.go");
        let mut bodies = Vec::new();
        let mut nodes = vec![root];
        while let Some(node) = nodes.pop() {
            nodes.extend(list_named_children(node));
            let name = match node.kind() {
                "function_declaration" => node
                    .child_by_field_name("name")
                    .map(|name| source[name.byte_range()].to_owned()),
                "method_declaration" => name_method(node, source),
                "type_declaration" => {
                    bodies.extend(list_type_bodies(node, source));
                    continue;
                }
                _ => continue,
            };
            let Some(name) = name else {
                continue;
            };
            let bare_name = name.rsplit('.').next().unwrap_or(&name);
            let is_test = is_test_file && is_test_name(bare_name);
            if let Some(body) = node.child_by_field_name("body")
                && !is_test
                && !opens_with_item(body)
            {
                bodies.extend(read_body_lines(name, node, body, source));
            }
        }
        bodies
    }

    fn is_generated(&self, source: &str) -> bool {
        GENERATED_MARKER.is_match(source)
    }

    fn style_rules(&self) -> &'static [Rule] {
        &[
            Rule::Filler,
            Rule::AvoidedWord,
            Rule::RestatedName,
            Rule::StartsWithName,
            Rule::CommentLength,
            Rule::CommentColon,
            Rule::SevenWords,
            Rule::VerbFirst,
            Rule::OneWordName,
            Rule::LongCondition,
            Rule::InnerComment,
        ]
    }

    fn is_exempt_note(&self, paragraph: &str) -> bool {
        DOC_NOTE_MARKER.is_match(paragraph)
    }

    /// Returns `Deprecated:` once for each paragraph it starts.
    fn list_tool_notes(&self, text: &str) -> Vec<String> {
        self.to_paragraphs(text)
            .into_iter()
            .filter(|paragraph| paragraph.starts_with(DEPRECATED_NOTE))
            .map(|_| DEPRECATED_NOTE.to_owned())
            .collect()
    }

    fn finish_rewrite(&self, folder: &Path, old: &str, new: &str) -> Result<String, Error> {
        format_if_old_is_formatted(&["gofmt"], folder, old, new)
    }

    /// Returns true for a directive or `+build` line, a linter's mark such as
    /// `nolint`, and the expected output of a test file's example.
    fn is_read_by_tools(&self, file: &Path, text: &str) -> bool {
        let lowercase = text.to_lowercase();
        let is_test_file = file.to_string_lossy().ends_with("_test.go");
        let first = read_lowercase_words(text.lines().next().unwrap_or(""));
        text.lines().any(is_directive)
            || LINTER_MARKS.iter().any(|mark| lowercase.contains(mark))
            || (is_test_file
                && (first.starts_with("output:") || first.starts_with("unordered output:")))
    }

    /// Returns true for a `/* */` comment and a cgo preamble.
    fn is_keep_only(&self, comment: Node, source: &str) -> bool {
        source[comment.byte_range()].starts_with("/*") || is_cgo_preamble(comment, source)
    }
}

/// Returns the first line inside each struct a `type` declaration holds.
fn list_type_bodies(declaration: Node, source: &str) -> Vec<BodyLines> {
    let mut cursor = declaration.walk();
    declaration
        .named_children(&mut cursor)
        .filter(|spec| spec.kind() == "type_spec")
        .filter_map(|spec| {
            let name = spec.child_by_field_name("name")?;
            let body = spec
                .child_by_field_name("type")
                .filter(|body| body.kind() == "struct_type")?;
            read_body_lines(source[name.byte_range()].to_owned(), spec, body, source)
        })
        .collect()
}

/// Returns the first line inside `body`, with the line above `code`, where a
/// doc comment would end.
fn read_body_lines(name: String, code: Node, body: Node, source: &str) -> Option<BodyLines> {
    let (open, close) = (body.start_position().row, body.end_position().row);
    Some(BodyLines {
        name,
        doc_end_line: code.start_position().row,
        first_inner_line: find_first_filled_line(source, open, close)?,
    })
}

/// Returns true when a function's first statement declares a type or a
/// constant, whose own comment may sit on the line above it.
fn opens_with_item(body: Node) -> bool {
    let statements = list_named_children(body)
        .into_iter()
        .find(|child| child.kind() == "statement_list");
    statements
        .and_then(|list| {
            list_named_children(list)
                .into_iter()
                .find(|statement| !statement.is_extra())
        })
        .is_some_and(|statement| {
            matches!(statement.kind(), "type_declaration" | "const_declaration")
        })
}

/// Returns the condition of an `if`, or of a `for` that runs while one holds,
/// which is Go's `while`. A three-part or `range` loop has no such condition.
fn find_condition(node: Node) -> Option<Node> {
    match node.kind() {
        "if_statement" => node.child_by_field_name("condition"),
        "for_statement" => list_named_children(node).into_iter().find(|child| {
            !matches!(
                child.kind(),
                "for_clause" | "range_clause" | "block" | "comment"
            )
        }),
        _ => None,
    }
}

/// Says what one node of a Go condition is. A `*` that reads a pointer, as in
/// `*verbose`, counts as the plain name it reads.
fn read_condition_part<'tree>(node: Node<'tree>, source: &str) -> PartShape<'tree> {
    let operator = node
        .child_by_field_name("operator")
        .map(|operator| &source[operator.byte_range()]);
    let operand = node.child_by_field_name("operand");
    match (node.kind(), operator) {
        ("binary_expression", Some("&&" | "||")) | ("parenthesized_expression", _) => {
            PartShape::Joins(list_named_children(node))
        }
        ("unary_expression", Some("!"))
            if operand.is_some_and(|inner| inner.kind() == "parenthesized_expression") =>
        {
            PartShape::Joins(list_named_children(operand.expect("checked above")))
        }
        ("unary_expression", Some("!")) if operand.is_some_and(is_named_part) => PartShape::Named,
        _ if is_named_part(node) => PartShape::Named,
        _ => PartShape::Unnamed,
    }
}

/// Returns true for a plain name, a field, or a call to one with plain
/// arguments.
fn is_named_part(node: Node) -> bool {
    is_plain_name(node) || is_plain_call(node, is_plain_name)
}

/// Returns true for a name, a field of one, or a `*` or `&` of one, such as
/// `ready`, `job.done`, `*verbose` or `&job`.
fn is_plain_name(node: Node) -> bool {
    match node.kind() {
        "identifier" => true,
        "parenthesized_expression" => list_named_children(node)
            .into_iter()
            .find(|child| !child.is_extra())
            .is_some_and(is_plain_name),
        "selector_expression" => node
            .child_by_field_name("operand")
            .is_some_and(is_plain_name),
        "unary_expression" => {
            let is_pointer_op = node
                .child_by_field_name("operator")
                .is_some_and(|operator| matches!(operator.kind(), "*" | "&"));
            let reads_plain = node
                .child_by_field_name("operand")
                .is_some_and(is_plain_name);
            is_pointer_op && reads_plain
        }
        _ => false,
    }
}

/// Names the code on a line that starts at column 0.
fn name_top_level_line(code: Node, line: &str, source: &str) -> Option<String> {
    if code.kind() == "method_declaration" {
        return name_method(code, source);
    }
    if let Some(keyword) = find_block_keyword(line) {
        // A block takes the name of its first entry, after `const` or `var`.
        let line_end = code.start_byte() + line.len();
        let first_entry = source[line_end..]
            .lines()
            .map(str::trim)
            .find(|entry| !entry.is_empty() && !entry.starts_with("//"))?;
        return Some(format!("{keyword} {}", find_declared_word(first_entry)?));
    }
    find_declared_word(line).map(String::from)
}

/// Returns a method's receiver type and name, joined by a dot.
fn name_method(method: Node, source: &str) -> Option<String> {
    let receiver = method.child_by_field_name("receiver")?.named_child(0)?;
    let receiver_type = receiver.child_by_field_name("type")?;
    let type_text = source[receiver_type.byte_range()].trim_start_matches('*');
    let type_name = find_leading_word(type_text.trim_start())?;
    let name = method.child_by_field_name("name")?;
    Some(format!("{type_name}.{}", &source[name.byte_range()]))
}

/// Returns true for a name `go test` runs, such as `TestTotal`, but not
/// `Testify`.
fn is_test_name(name: &str) -> bool {
    TEST_PREFIXES.iter().any(|prefix| {
        name.strip_prefix(prefix)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_lowercase()))
    })
}

/// Returns true when the name's first word is `New` or `new`.
fn starts_with_word_new(name: &str) -> bool {
    ["New", "new"].iter().any(|word| {
        name.strip_prefix(word)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_lowercase()))
    })
}

/// Returns the top-level declaration that holds `node`.
fn find_top_level(node: Node) -> Node {
    let mut top = node;
    while let Some(parent) = top.parent()
        && parent.parent().is_some()
    {
        top = parent;
    }
    top
}

/// Returns the rest of the line from `start`, without its newline.
fn read_line_from(source: &str, start: usize) -> &str {
    source[start..].lines().next().unwrap_or("")
}

/// Returns `const` or `var` when the line opens a block of them.
fn find_block_keyword(line: &str) -> Option<&'static str> {
    ["const", "var"].into_iter().find(|keyword| {
        line.strip_prefix(keyword)
            .is_some_and(|rest| rest.trim() == "(")
    })
}

/// Returns the name a line declares, such as `SaveAnswer` in
/// `func SaveAnswer(`. Each approval is filed under that name, so reading it
/// any other way would make earlier approvals stop matching.
fn find_declared_word(line: &str) -> Option<&str> {
    for keyword in ["func", "type", "const", "var", "package"] {
        if let Some(rest) = line.strip_prefix(keyword)
            && rest.starts_with(char::is_whitespace)
            && let Some(word) = find_leading_word(rest.trim_start())
        {
            return Some(word);
        }
    }
    find_leading_word(line)
}

/// Returns the letters, digits and underscores that start `text`.
fn find_leading_word(text: &str) -> Option<&str> {
    let end = text
        .find(|c: char| !c.is_alphanumeric() && c != '_')
        .unwrap_or(text.len());
    if end == 0 { None } else { Some(&text[..end]) }
}

/// Returns true for a line Go's tools read, such as `//go:generate`.
fn is_tool_line(comment: &str) -> bool {
    let Some(rest) = comment.strip_prefix("//") else {
        return false;
    };
    if ["line ", "extern ", "export "]
        .iter()
        .any(|word| rest.starts_with(word))
    {
        return true;
    }
    // A tool name, a colon and a word, with no space after `//`.
    let Some((tool, after)) = rest.split_once(':') else {
        return false;
    };
    let is_word_char = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    !tool.is_empty() && tool.chars().all(is_word_char) && after.starts_with(is_word_char)
}

/// Returns a comment line without its `//`, lowercased, with single spaces
/// between words.
fn read_lowercase_words(line: &str) -> String {
    let words = line.trim_start().trim_start_matches("//");
    words
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Returns true for a line in Go's directive form, with no space after `//`,
/// such as `//nolint` or `//go:generate`, and for a `+build` line.
fn is_directive(line: &str) -> bool {
    let Some(rest) = line.trim_start().strip_prefix("//") else {
        return false;
    };
    rest.starts_with(|c: char| !c.is_whitespace())
        || rest.trim_start().to_lowercase().starts_with("+build")
}

/// Returns true for a comment just above `import "C"`, alone or in a list,
/// which cgo compiles as C.
fn is_cgo_preamble(comment: Node, source: &str) -> bool {
    let mut next = comment.next_sibling();
    while let Some(node) = next
        && node.kind() == "comment"
    {
        next = node.next_sibling();
    }
    let Some(code) = next else {
        return false;
    };
    let imports_c = |spec: Node| {
        spec.child_by_field_name("path")
            .is_some_and(|path| source[path.byte_range()].trim_matches(['"', '`']) == "C")
    };
    let mut cursor = code.walk();
    match code.kind() {
        "import_spec" => imports_c(code),
        // `import "C"` holds one spec, and `import (...)` holds a list of them.
        "import_declaration" => code.named_children(&mut cursor).any(|child| {
            let mut list_cursor = child.walk();
            imports_c(child) || child.named_children(&mut list_cursor).any(imports_c)
        }),
        _ => false,
    }
}
