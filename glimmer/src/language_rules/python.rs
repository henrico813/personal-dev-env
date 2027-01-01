//! This module finds Python's `#` comments and docstrings. Each one's text
//! matches what approvals saved earlier hold, except next to a tool line, so
//! approved comments do not look changed. Read the
//! `PythonRules::classify_node(node, source)`,
//! `PythonRules::name_comment(comment, code_below, source)` and
//! `PythonRules::list_definitions(file, root, source)` functions to understand
//! the module.

use std::collections::BTreeSet;
use std::iter::successors;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use tree_sitter::{Language, Node};

use super::conditions::{self, PartShape, is_plain_call, list_named_children};
use super::{
    LanguageRules, docstrings, find_first_filled_line, is_inside, line_comments, nodes_starting_at,
    run_with_input,
};
use crate::shared::comments::{
    BodyLines, CommentStyle, Definition, DocstringFacts, LongCondition, NameCheck,
};
use crate::shared::style_rules::Rule;
use crate::shared::{Error, ErrorCode};

/// Words that start a Python tool comment, just after its `#`.
const TOOL_PREFIXES: [&str; 13] = [
    "type:",
    "pragma:",
    "fmt:",
    "ruff:",
    "pylint:",
    "mypy:",
    "pyright:",
    "isort:",
    "coding:",
    "flake8:",
    "ty:",
    "yapf:",
    "pyre-ignore",
];

/// Compiles the source read from stdin and prints its warnings as JSON.
const COMPILE_SCRIPT: &str = "\
import json, sys, warnings
with warnings.catch_warnings(record=True) as caught:
    warnings.simplefilter('always')
    compile(sys.stdin.buffer.read(), '<file>', 'exec', dont_inherit=True)
print(json.dumps([str(warning.message) for warning in caught]))
";

/// Words that start a Python tool comment only when whole, so `# noqa`
/// counts and `# noqab` does not.
const TOOL_WORDS: [&str; 2] = ["noqa", "nosec"];

/// Words that mark a `#` comment a linter, type checker or formatter reads,
/// wherever they sit in it, in any case.
const TOOL_MARKS: [&str; 11] = [
    "noqa", "type:", "pragma", "pyre-", "pylint:", "mypy:", "nosec", "fmt:", "isort:", "pyright:",
    "pyrefly:",
];

/// Lists the decorators that mark a property, whose name needs no verb.
const PROPERTY_DECORATORS: [&str; 5] =
    ["cached_property", "deleter", "getter", "property", "setter"];

/// Matches a name Python, unittest, http.server or pytest requires, and `main`.
static FRAMEWORK_NAME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:__\w+__|main|setUp\w*|tearDown\w*|asyncSetUp|asyncTearDown|do_[A-Z]+|pytest_\w+)$",
    )
    .expect("the pattern is valid")
});

static GENERATED_MARKER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^# (?:Code generated .* DO NOT EDIT\.$|@generated\b)")
        .expect("the pattern is valid")
});

/// Matches a tool comment such as `# noqa` after prose in the same comment.
static TRAILING_TOOL_COMMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\s*#\s*(?:noqa\b|type:|pragma:).*").expect("the pattern is valid")
});

pub struct PythonRules;

impl LanguageRules for PythonRules {
    fn grammar(&self) -> Language {
        tree_sitter_python::LANGUAGE.into()
    }

    fn name(&self) -> &'static str {
        "python"
    }

    fn classify_node(&self, node: Node, source: &str) -> Option<CommentStyle> {
        match node.kind() {
            "comment" if is_tool_line(&source[node.byte_range()]) => None,
            "comment" if is_encoding_line(node, source) => None,
            "comment" => Some(CommentStyle::Hash),
            "string" | "parenthesized_expression" if is_docstring(node, source) => {
                Some(CommentStyle::Docstring)
            }
            _ => None,
        }
    }

    fn name_comment(
        &self,
        comment: Node,
        code_below: Option<Node>,
        source: &str,
    ) -> Option<String> {
        // Approvals saved earlier give a docstring in parentheses no name, so
        // this gives it none too and those approvals still match.
        if comment.kind() == "parenthesized_expression" {
            return None;
        }
        if comment.kind() == "string" {
            // A docstring sits in a statement in the module or in a body.
            let body = comment.parent()?.parent()?;
            if body.kind() == "module" {
                return Some("<module>".to_string());
            }
            return self.name_docstring_owner(body.parent()?, source);
        }
        self.name_code_below(code_below?, source)
    }

    fn name_code_below(&self, code: Node, source: &str) -> Option<String> {
        let statement = find_named_statement(code)?;
        let mut outer = successors(statement.parent(), Node::parent);
        // A comment in a function body describes no one item.
        if outer.any(|node| node.kind() == "function_definition") {
            return None;
        }
        Some(format!("# {}", find_dotted_name(statement, source)?))
    }

    fn name_docstring_owner(&self, definition: Node, source: &str) -> Option<String> {
        if !matches!(
            definition.kind(),
            "function_definition" | "class_definition"
        ) {
            return None;
        }
        find_dotted_name(definition, source)
    }

    fn to_plain_words(&self, text: &str) -> String {
        if text.trim_start().starts_with('#') {
            line_comments::to_plain_words(text, "#")
        } else {
            docstrings::to_plain_words(text)
        }
    }

    fn to_paragraphs(&self, text: &str) -> Vec<String> {
        if !text.trim_start().starts_with('#') {
            return docstrings::to_paragraphs(text);
        }
        let lines: Vec<String> = text
            .lines()
            .map(|line| match line.split_once('#') {
                Some((indent, words)) => {
                    format!("{indent}#{}", TRAILING_TOOL_COMMENT.replace(words, ""))
                }
                None => line.to_owned(),
            })
            .collect();
        line_comments::to_paragraphs(&lines.join("\n"), "#")
    }

    /// Returns a `#` comment's lines joined for the length and colon rules,
    /// examples included, or `None` for a docstring.
    fn join_unfiltered_lines(&self, text: &str) -> Option<String> {
        if !text.trim_start().starts_with('#') {
            return None;
        }
        let words: Vec<String> = text
            .lines()
            .map(|line| {
                let words = line.trim_start().strip_prefix('#').unwrap_or(line);
                TRAILING_TOOL_COMMENT.replace(words, "").trim().to_owned()
            })
            .collect();
        Some(words.join(" "))
    }

    /// Returns each function and class, with the lines that belong to it alone.
    fn list_definitions(&self, _file: &Path, root: Node, source: &str) -> Vec<Definition> {
        let mut definitions = Vec::new();
        let mut nodes = vec![root];
        while let Some(node) = nodes.pop() {
            if matches!(node.kind(), "function_definition" | "class_definition")
                && let Some(definition) = read_definition(node, source)
            {
                definitions.push(definition);
            }
            let mut cursor = node.walk();
            let children: Vec<Node> = node.named_children(&mut cursor).collect();
            nodes.extend(children.into_iter().rev());
        }
        definitions
    }

    fn list_long_conditions(&self, root: Node, source: &str) -> Vec<LongCondition> {
        conditions::list_long_conditions(root, source, find_condition, read_condition_part)
    }

    /// Returns the line after the docstring of each function and class,
    /// leaving out tests and enums.
    fn list_body_lines(&self, _file: &Path, root: Node, source: &str) -> Vec<BodyLines> {
        let mut bodies = Vec::new();
        let mut nodes = vec![root];
        while let Some(node) = nodes.pop() {
            nodes.extend(list_named_children(node));
            let is_function = node.kind() == "function_definition";
            let is_class = node.kind() == "class_definition" && !is_enum_class(node, source);
            let is_definition = is_function || is_class;
            if !is_definition {
                continue;
            }
            let is_test = read_definition(node, source)
                .and_then(|definition| definition.docstring)
                .is_some_and(|facts| facts.is_test);
            if is_test {
                continue;
            }
            let (Some(name), Some(docstring)) = (
                find_dotted_name(node, source),
                find_docstring_statement(node, source),
            ) else {
                continue;
            };
            if is_followed_by_definition(docstring) {
                continue;
            }
            let doc_end = docstring.end_position().row;
            let last = node.end_position().row;
            if let Some(first_inner_line) = find_first_filled_line(source, doc_end, last + 1) {
                bodies.push(BodyLines {
                    name,
                    doc_end_line: doc_end + 1,
                    first_inner_line,
                });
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
            Rule::Docstring,
            Rule::SummaryLine,
            Rule::TestWhy,
            Rule::SectionHeading,
        ]
    }

    fn lay_out_plain_words(&self, words: &str, old_text: &str) -> String {
        if old_text.trim_start().starts_with('#') {
            line_comments::lay_out_plain_words(words, old_text, "#")
        } else {
            docstrings::lay_out_plain_words(words, old_text)
        }
    }

    /// Refuses new text that Python cannot compile or that adds a warning, such
    /// as an invalid escape. When this machine's Python cannot compile the old
    /// file, only a new backslash is refused, since it could start an escape.
    fn finish_rewrite(&self, folder: &Path, old: &str, new: &str) -> Result<String, Error> {
        if read_file_header(old) != read_file_header(new) {
            return Err(Error {
                code: ErrorCode::WouldNotWrite,
                message: "The new text changes the encoding or `#!` line Python reads.".to_owned(),
            });
        }
        let Ok(mut old_warnings) = list_compile_warnings(folder, old) else {
            if new.matches('\\').count() > old.matches('\\').count() {
                return Err(Error {
                    code: ErrorCode::WouldNotWrite,
                    message:
                        "This Python cannot compile the file, so it cannot check a new backslash."
                            .to_owned(),
                });
            }
            return Ok(new.to_owned());
        };
        let new_warnings = list_compile_warnings(folder, new).map_err(|reason| Error {
            code: ErrorCode::WouldNotWrite,
            message: format!("Python cannot compile the new text. {reason}"),
        })?;
        for warning in new_warnings {
            let Some(index) = old_warnings.iter().position(|old| *old == warning) else {
                return Err(Error {
                    code: ErrorCode::WouldNotWrite,
                    message: format!("The new text adds the Python warning \"{warning}\"."),
                });
            };
            old_warnings.swap_remove(index);
        }
        Ok(new.to_owned())
    }

    /// Returns true for a `#` comment that holds a tool's mark, such as
    /// `noqa` or `pragma`.
    fn is_read_by_tools(&self, _file: &Path, text: &str) -> bool {
        let text = text.to_lowercase();
        text.trim_start().starts_with('#') && TOOL_MARKS.iter().any(|mark| text.contains(mark))
    }

    /// Returns true for a comment inside an f-string's braces, which is part
    /// of the string's text when the braces end in `=`.
    fn is_keep_only(&self, comment: Node, _source: &str) -> bool {
        is_inside(comment, &["string"])
    }
}

/// Returns the definition or one-name assignment that starts where
/// `code` does.
fn find_named_statement(code: Node) -> Option<Node> {
    nodes_starting_at(code).find_map(|node| match node.kind() {
        "decorated_definition" => node.child_by_field_name("definition"),
        "function_definition" | "class_definition" => Some(node),
        "assignment" if is_one_name_assignment(node) => Some(node),
        _ => None,
    })
}

/// Returns a function or class with its name rules and docstring facts.
fn read_definition(node: Node, source: &str) -> Option<Definition> {
    let name = find_dotted_name(node, source)?;
    let bare_name = read_name(node, source)?;
    let decorated = node
        .parent()
        .filter(|parent| parent.kind() == "decorated_definition");
    let decorators = decorated.map_or_else(Vec::new, |outer| list_decorator_names(outer, source));
    let is_function = node.kind() == "function_definition";
    let is_test = is_function && bare_name.starts_with("test");
    let name_check =
        if !is_function || FRAMEWORK_NAME.is_match(bare_name) || decorators.contains(&"override") {
            NameCheck::Skip
        } else if is_test
            || decorators
                .iter()
                .any(|decorator| *decorator == "fixture" || PROPERTY_DECORATORS.contains(decorator))
        {
            NameCheck::WordCount
        } else {
            NameCheck::WordCountAndVerb
        };
    let is_dunder = bare_name.starts_with("__") && bare_name.ends_with("__");
    let is_in_class = decorated
        .unwrap_or(node)
        .parent()
        .and_then(|block| block.parent())
        .is_some_and(|outer| outer.kind() == "class_definition");
    Some(Definition {
        line: node.start_position().row + 1,
        name_check,
        docstring: Some(DocstringFacts {
            text: read_docstring_text(node, source),
            own_lines: list_own_lines(decorated.unwrap_or(node), node),
            is_required: !is_dunder || bare_name == "__init__",
            is_test,
        }),
        name,
        is_method: is_function && is_in_class,
    })
}

/// Returns the last part of each decorator, such as `fixture` for
/// `@pytest.fixture(scope="module")`.
fn list_decorator_names<'source>(decorated: Node, source: &'source str) -> Vec<&'source str> {
    let mut cursor = decorated.walk();
    decorated
        .named_children(&mut cursor)
        .filter(|child| child.kind() == "decorator")
        .filter_map(|decorator| {
            let mut expression = decorator.named_child(0)?;
            if expression.kind() == "call" {
                expression = expression.child_by_field_name("function")?;
            }
            let name = match expression.kind() {
                "attribute" => expression.child_by_field_name("attribute")?,
                "identifier" => expression,
                _ => return None,
            };
            Some(&source[name.byte_range()])
        })
        .collect()
}

/// Returns the text between a definition's docstring quotes, or `None` when
/// it has no docstring.
fn read_docstring_text(definition: Node, source: &str) -> Option<String> {
    let mut expression = find_docstring_statement(definition, source)?.named_child(0)?;
    while expression.kind() == "parenthesized_expression" {
        expression = expression.named_child(0)?;
    }
    docstrings::read_string_body(&source[expression.byte_range()]).map(str::to_owned)
}

/// Returns the statement that holds a definition's docstring, or `None` when
/// it has no docstring.
fn find_docstring_statement<'tree>(definition: Node<'tree>, source: &str) -> Option<Node<'tree>> {
    let body = definition.child_by_field_name("body")?;
    let mut cursor = body.walk();
    let first = body
        .named_children(&mut cursor)
        .find(|child| child.kind() != "comment")?;
    is_docstring(first.named_child(0)?, source).then_some(first)
}

/// Returns true when the statement after `docstring` defines a function or
/// class, whose own comment may sit on the line above it.
fn is_followed_by_definition(docstring: Node) -> bool {
    successors(docstring.next_named_sibling(), Node::next_named_sibling)
        .find(|statement| !statement.is_extra())
        .is_some_and(|statement| {
            matches!(
                statement.kind(),
                "function_definition" | "class_definition" | "decorated_definition"
            )
        })
}

/// Returns true when a class subclasses an enum, such as `Enum`, `IntEnum` or
/// `enum.Flag`, since each member there is its own item with its own comment.
fn is_enum_class(class: Node, source: &str) -> bool {
    let Some(bases) = class.child_by_field_name("superclasses") else {
        return false;
    };
    list_named_children(bases).into_iter().any(|base| {
        let base_name = source[base.byte_range()].rsplit('.').next().unwrap_or("");
        base_name.ends_with("Enum") || base_name.ends_with("Flag")
    })
}

/// Returns the condition of an `if`, `elif` or `while`, or of a conditional
/// expression such as `a if ready else b`.
fn find_condition(node: Node) -> Option<Node> {
    match node.kind() {
        "if_statement" | "elif_clause" | "while_statement" => node.child_by_field_name("condition"),
        "conditional_expression" => list_named_children(node)
            .into_iter()
            .filter(|child| !child.is_extra())
            .nth(1),
        _ => None,
    }
}

/// Says what one node of a Python condition is.
fn read_condition_part<'tree>(node: Node<'tree>, source: &str) -> PartShape<'tree> {
    match node.kind() {
        "boolean_operator" | "parenthesized_expression" => {
            PartShape::Joins(list_named_children(node))
        }
        "named_expression" => {
            let name = node.child_by_field_name("name");
            PartShape::Binds(
                name.map(|name| source[name.byte_range()].to_owned())
                    .into_iter()
                    .collect(),
            )
        }
        "not_operator" => match node.child_by_field_name("argument") {
            Some(argument) if argument.kind() == "parenthesized_expression" => {
                PartShape::Joins(list_named_children(argument))
            }
            Some(argument) if is_named_part(argument) => PartShape::Named,
            _ => PartShape::Unnamed,
        },
        _ if is_named_part(node) => PartShape::Named,
        _ => PartShape::Unnamed,
    }
}

/// Returns true for a plain name, an attribute, or a call to one with plain
/// arguments.
fn is_named_part(node: Node) -> bool {
    is_plain_name(node) || is_plain_call(node, is_plain_name)
}

/// Returns true for a name or an attribute of one, such as `ready` or
/// `self.done`.
fn is_plain_name(node: Node) -> bool {
    match node.kind() {
        "identifier" => true,
        "attribute" => node
            .child_by_field_name("object")
            .is_some_and(is_plain_name),
        _ => false,
    }
}

/// Returns the lines from a definition's first decorator to its end, leaving
/// out the definitions inside it, so a change there counts for them alone.
fn list_own_lines(decorated: Node, definition: Node) -> BTreeSet<usize> {
    let mut lines = list_lines(decorated);
    let mut cursor = definition.walk();
    let mut nodes: Vec<Node> = definition.named_children(&mut cursor).collect();
    while let Some(node) = nodes.pop() {
        if matches!(
            node.kind(),
            "function_definition" | "class_definition" | "decorated_definition"
        ) {
            for line in list_lines(node) {
                lines.remove(&line);
            }
            continue;
        }
        let mut cursor = node.walk();
        nodes.extend(node.named_children(&mut cursor));
    }
    lines
}

/// Returns the lines a node spans, counting from 1.
fn list_lines(node: Node) -> BTreeSet<usize> {
    (node.start_position().row + 1..=node.end_position().row + 1).collect()
}

/// Returns true for an assignment to one plain name, such as `limit = 5`,
/// since approvals saved earlier are filed only under those.
fn is_one_name_assignment(assignment: Node) -> bool {
    let left = assignment.child_by_field_name("left");
    let right = assignment.child_by_field_name("right");
    left.is_some_and(|left| left.kind() == "identifier")
        && right.is_none_or(|right| right.kind() != "assignment")
}

/// Returns the statement's name after the names of the classes and
/// functions around it, joined by dots.
fn find_dotted_name(statement: Node, source: &str) -> Option<String> {
    let mut names = vec![read_name(statement, source)?];
    for outer in successors(statement.parent(), Node::parent) {
        if matches!(outer.kind(), "function_definition" | "class_definition") {
            names.push(read_name(outer, source)?);
        }
    }
    names.reverse();
    Some(names.join("."))
}

/// Returns the name a definition or assignment gives.
fn read_name<'source>(statement: Node, source: &'source str) -> Option<&'source str> {
    let field = if statement.kind() == "assignment" {
        "left"
    } else {
        "name"
    };
    Some(&source[statement.child_by_field_name(field)?.byte_range()])
}

/// Returns true for a comment Python's tools read, such as `# noqa`.
fn is_tool_line(comment: &str) -> bool {
    let Some(rest) = comment.strip_prefix('#') else {
        return false;
    };
    let rest = rest.trim_start();
    if rest.starts_with('!') || rest.starts_with("-*-") {
        return true;
    }
    let starts_with_word = |word: &str| {
        rest.strip_prefix(word)
            .is_some_and(|after| !after.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
    };
    TOOL_WORDS.iter().any(|word| starts_with_word(word))
        || TOOL_PREFIXES.iter().any(|prefix| rest.starts_with(prefix))
}

/// Returns true for an encoding line such as `# vim: fileencoding=utf-8`,
/// which Python reads only on the first two lines.
fn is_encoding_line(comment: Node, source: &str) -> bool {
    let text = &source[comment.byte_range()];
    comment.start_position().row < 2 && (text.contains("coding:") || text.contains("coding="))
}

/// Returns whether line 1 is a `#!` line and the encoding Python reads from
/// lines 1 and 2, as PEP 263 says.
fn read_file_header(source: &str) -> (bool, Option<String>) {
    let mut encoding = None;
    for line in source.split('\n').take(2) {
        encoding = find_encoding_name(line);
        let code = line.trim_start_matches([' ', '\t', '\x0c']);
        // Python reads line 2 only when line 1 is blank or a comment.
        let blank_or_comment = code.is_empty() || code.starts_with(['#', '\r']);
        if encoding.is_some() || !blank_or_comment {
            break;
        }
    }
    (source.starts_with("#!"), encoding)
}

/// Returns the lowercased name in an encoding line, such as `latin-1` in
/// `# -*- coding: latin-1 -*-`.
fn find_encoding_name(line: &str) -> Option<String> {
    if !line
        .trim_start_matches([' ', '\t', '\x0c'])
        .starts_with('#')
    {
        return None;
    }
    line.match_indices("coding").find_map(|(index, word)| {
        let rest = line[index + word.len()..].strip_prefix([':', '='])?;
        let rest = rest.trim_start_matches([' ', '\t']);
        let is_name_char = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        let end = rest.find(|c: char| !is_name_char(c)).unwrap_or(rest.len());
        (end > 0).then(|| rest[..end].to_lowercase())
    })
}

/// Returns true when a string, maybe in parentheses, is the first
/// statement of a module, class or function.
fn is_docstring(expression: Node, source: &str) -> bool {
    if !is_grouped_string(expression, source) {
        return false;
    }
    let Some(statement) = expression.parent() else {
        return false;
    };
    let Some(body) = statement.parent() else {
        return false;
    };
    let can_hold_docstring = match body.kind() {
        "module" => true,
        "block" => body.parent().is_some_and(|owner| {
            matches!(owner.kind(), "function_definition" | "class_definition")
        }),
        _ => false,
    };
    if statement.kind() != "expression_statement" || !can_hold_docstring {
        return false;
    }
    // A comment above the docstring is a named child too.
    let mut cursor = body.walk();
    let mut children = body.named_children(&mut cursor);
    children.find(|child| child.kind() != "comment") == Some(statement)
}

/// Returns true for a string literal, alone or inside grouping
/// parentheses such as `("""Saves it.""")`.
fn is_grouped_string(node: Node, source: &str) -> bool {
    match node.kind() {
        "string" => {
            let text = &source[node.byte_range()];
            let prefix = &text[..text.find(['"', '\'']).unwrap_or(0)];
            // Python's docstring rule skips f-strings, t-strings and bytes, which are code.
            !prefix.contains(['f', 'F', 't', 'T', 'b', 'B'])
        }
        "parenthesized_expression" => node
            .named_child(0)
            .is_some_and(|inner| is_grouped_string(inner, source)),
        _ => false,
    }
}

/// Returns the warnings Python gives when it compiles `source`, or why it
/// cannot compile it.
fn list_compile_warnings(folder: &Path, source: &str) -> Result<Vec<String>, String> {
    let printed = run_with_input(&["python3", "-c", COMPILE_SCRIPT], folder, source)?;
    serde_json::from_str(&printed).map_err(|error| error.to_string())
}
