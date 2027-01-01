//! This module finds Rust's line comments, block comments and `#[doc]`, names
//! the code each describes, and lists the code examples rustdoc reads as Rust
//! code. Read the `RustRules::classify_node(node, source)`,
//! `RustRules::name_code_below(code, source)` and `RustRules::list_doc_tests(text)`
//! functions to understand the module.

use std::iter::successors;
use std::path::Path;

use tree_sitter::{Language, Node};

use super::conditions::{self, PartShape, is_plain_call, list_named_children};
use super::{
    LanguageRules, find_first_filled_line, format_if_old_is_formatted, is_inside, line_comments,
    nodes_starting_at,
};
use crate::shared::Error;
use crate::shared::comments::{BodyLines, CommentStyle, Definition, LongCondition, NameCheck};
use crate::shared::style_rules::Rule;

/// Words that start a comment line a tool reads, in any case.
const TOOL_MARKS: [&str; 1] = ["safety:"];

/// Lists the words in a code fence's info string that make rustdoc read the
/// block as Rust. `edition2021` and `ignore-wasm32` match by their start.
const RUST_FENCE_WORDS: [&str; 7] = [
    "rust",
    "ignore",
    "no_run",
    "should_panic",
    "compile_fail",
    "test_harness",
    "standalone_crate",
];

pub struct RustRules;

impl LanguageRules for RustRules {
    fn grammar(&self) -> Language {
        tree_sitter_rust::LANGUAGE.into()
    }

    fn name(&self) -> &'static str {
        "rust"
    }

    fn classify_node(&self, node: Node, source: &str) -> Option<CommentStyle> {
        match node.kind() {
            "line_comment" => Some(find_line_style(node)),
            "block_comment" => Some(CommentStyle::Block),
            "attribute_item" | "inner_attribute_item" if is_doc_attribute(node, source) => {
                Some(CommentStyle::DocAttribute)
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
        if is_module_doc(comment) {
            return Some("<module>".to_string());
        }
        self.name_code_below(code_below?, source)
    }

    fn name_code_below(&self, code: Node, source: &str) -> Option<String> {
        let item = find_item(code)?;
        let mut names = vec![name_item(item, source)?];
        for outer in successors(item.parent(), Node::parent) {
            match outer.kind() {
                // A comment in a function body describes no one item.
                "block" => return None,
                "impl_item" => names.push(read_impl_type(outer, source)?.to_string()),
                "mod_item" | "trait_item" | "struct_item" | "enum_item" | "union_item" => {
                    names.push(name_item(outer, source)?);
                }
                _ => {}
            }
        }
        names.reverse();
        Some(names.join("::"))
    }

    fn to_plain_words(&self, text: &str) -> String {
        line_comments::to_plain_words(text, find_line_marker(text))
    }

    fn to_paragraphs(&self, text: &str) -> Vec<String> {
        line_comments::to_paragraphs(text, find_line_marker(text))
    }

    /// Returns each function and method whose name this code chose, so not
    /// one in an `extern` block.
    fn list_definitions(&self, _file: &Path, root: Node, source: &str) -> Vec<Definition> {
        let mut definitions = Vec::new();
        let mut nodes = vec![root];
        while let Some(node) = nodes.pop() {
            let is_function = node.kind() == "function_item"
                || (node.kind() == "function_signature_item"
                    && node
                        .parent()
                        .and_then(|list| list.parent())
                        .map(|item| item.kind())
                        == Some("trait_item"));
            if is_function && let Some(name) = name_function(node, source) {
                definitions.push(Definition {
                    line: node.start_position().row + 1,
                    name_check: choose_name_check(node, source),
                    name,
                    docstring: None,
                    is_method: node
                        .parent()
                        .and_then(|list| list.parent())
                        .is_some_and(|item| matches!(item.kind(), "impl_item" | "trait_item")),
                });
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

    /// Returns the first line inside each function, method, struct and union.
    fn list_body_lines(&self, _file: &Path, root: Node, source: &str) -> Vec<BodyLines> {
        let mut bodies = Vec::new();
        let mut nodes = vec![root];
        while let Some(node) = nodes.pop() {
            nodes.extend(list_named_children(node));
            let is_function = node.kind() == "function_item";
            let is_type = matches!(node.kind(), "struct_item" | "union_item");
            let name = if is_function {
                name_function(node, source).filter(|_| !is_test_function(node, source))
            } else if is_type {
                name_item(node, source)
            } else {
                None
            };
            let (Some(name), Some(body)) = (name, node.child_by_field_name("body")) else {
                continue;
            };
            if opens_with_item(body) {
                continue;
            }
            let (open, close) = (body.start_position().row, body.end_position().row);
            if let Some(first_inner_line) = find_first_filled_line(source, open, close) {
                bodies.push(BodyLines {
                    name,
                    doc_end_line: find_doc_end_line(node, source),
                    first_inner_line,
                });
            }
        }
        bodies
    }

    fn style_rules(&self) -> &'static [Rule] {
        &[
            Rule::Filler,
            Rule::AvoidedWord,
            Rule::RestatedName,
            Rule::StartsWithName,
            Rule::SevenWords,
            Rule::VerbFirst,
            Rule::OneWordName,
            Rule::LongCondition,
            Rule::InnerComment,
        ]
    }

    fn lay_out_plain_words(&self, words: &str, old_text: &str) -> String {
        line_comments::lay_out_plain_words(words, old_text, find_line_marker(old_text))
    }

    fn finish_rewrite(&self, folder: &Path, old: &str, new: &str) -> Result<String, Error> {
        // Without an edition, rustfmt cannot parse 2024 syntax such as let chains.
        format_if_old_is_formatted(&["rustfmt", "--edition", "2024"], folder, old, new)
    }

    /// Returns true for a `/* */` comment and for any comment inside a macro
    /// call or definition, where a macro can read a `///` line as code.
    fn is_keep_only(&self, comment: Node, _source: &str) -> bool {
        comment.kind() == "block_comment"
            || is_inside(comment, &["token_tree", "token_tree_pattern"])
    }

    /// Returns true for `//!`, `/*!` and `#![doc]` comments, which describe
    /// the module rather than the item below them.
    fn is_module_doc(&self, text: &str) -> bool {
        let trimmed = text.trim_start();
        trimmed.starts_with("//!") || trimmed.starts_with("/*!") || trimmed.starts_with("#![")
    }

    /// Returns true when a line starts with a mark a tool reads, such as
    /// `SAFETY:` above an unsafe block.
    fn is_read_by_tools(&self, _file: &Path, text: &str) -> bool {
        text.lines().any(|line| {
            let words = line
                .trim_start()
                .trim_start_matches(['/', '!'])
                .trim_start();
            TOOL_MARKS
                .iter()
                .any(|mark| words.to_lowercase().starts_with(mark))
        })
    }

    /// Returns each block of a `///` or `//!` comment that rustdoc reads as
    /// Rust code, its fence lines included, with each line's end trimmed.
    fn list_doc_tests(&self, text: &str) -> Vec<String> {
        let marker = find_line_marker(text);
        // `find_line_marker` gives `//` for every other comment, block comments too. rustdoc reads
        // only `///` and `//!` here, since a block doc comment takes no reword.
        if marker == "//" || text.trim_start().starts_with("////") {
            return Vec::new();
        }
        let bodies: Option<Vec<String>> = text
            .lines()
            .map(|line| {
                let body = line.trim_start().strip_prefix(marker)?;
                Some(body.replace('\t', "    ").trim_end().to_owned())
            })
            .collect();
        bodies.map_or_else(Vec::new, |bodies| find_doc_test_blocks(&bodies))
    }
}

/// Returns the line, counting from 1, just above `item` and the attributes
/// over it, where its doc comment would end.
fn find_doc_end_line(item: Node, source: &str) -> usize {
    let top = successors(item.prev_named_sibling(), Node::prev_named_sibling)
        .take_while(|node| node.kind() == "attribute_item" && !is_doc_attribute(*node, source))
        .last()
        .unwrap_or(item);
    top.start_position().row
}

/// Returns the condition of an `if` or a `while`.
fn find_condition(node: Node) -> Option<Node> {
    match node.kind() {
        "if_expression" | "while_expression" => node.child_by_field_name("condition"),
        _ => None,
    }
}

/// Says what one node of a Rust condition is. A `*` that reads a reference, as
/// in `*done`, counts as the plain name it reads.
fn read_condition_part<'tree>(node: Node<'tree>, source: &str) -> PartShape<'tree> {
    let operator = node
        .child_by_field_name("operator")
        .map(|operator| &source[operator.byte_range()]);
    match (node.kind(), operator) {
        ("binary_expression", Some("&&" | "||"))
        | ("let_chain" | "parenthesized_expression", _) => {
            PartShape::Joins(list_named_children(node))
        }
        ("let_condition", _) => {
            let pattern = node.child_by_field_name("pattern");
            PartShape::Binds(
                pattern.map_or_else(Vec::new, |pattern| list_bound_names(pattern, source)),
            )
        }
        ("unary_expression", _) => {
            let mark = node.child(0).map(|mark| &source[mark.byte_range()]);
            let operand = find_first_code_child(node);
            let is_negation = mark == Some("!");
            if is_negation
                && let Some(inner) = operand
                && inner.kind() == "parenthesized_expression"
            {
                return PartShape::Joins(list_named_children(inner));
            }
            let is_negated_name = is_negation && operand.is_some_and(is_named_part);
            let is_plain_deref = is_named_part(node);
            if is_negated_name || is_plain_deref {
                PartShape::Named
            } else {
                PartShape::Unnamed
            }
        }
        _ if is_named_part(node) => PartShape::Named,
        _ => PartShape::Unnamed,
    }
}

/// Returns true when the first code in a body, past its attributes, is an item
/// such as a nested `fn` or `struct`, whose own doc comment may sit on the
/// line above it.
fn opens_with_item(body: Node) -> bool {
    list_named_children(body)
        .into_iter()
        .find(|child| !child.is_extra() && child.kind() != "attribute_item")
        .is_some_and(|child| child.kind().ends_with("_item"))
}

/// Returns the names a `let` pattern binds, leaving out matched types, paths,
/// range bounds and bare uppercase variants or constants such as `None`.
fn list_bound_names(pattern: Node, source: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut nodes = vec![pattern];
    while let Some(node) = nodes.pop() {
        if matches!(
            node.kind(),
            "scoped_identifier" | "range_pattern" | "const_block"
        ) {
            continue;
        }
        let text = &source[node.byte_range()];
        let is_bare_binding =
            node.kind() == "identifier" && !text.starts_with(|c: char| c.is_ascii_uppercase());
        let is_field_binding = node.kind() == "shorthand_field_identifier";
        if is_bare_binding || is_field_binding {
            names.push(text.to_owned());
        }
        let matched_type = node.child_by_field_name("type");
        nodes.extend(
            list_named_children(node)
                .into_iter()
                .filter(|child| Some(*child) != matched_type),
        );
    }
    names
}

/// Returns true for a plain name, a field, or a call to one with plain
/// arguments.
fn is_named_part(node: Node) -> bool {
    is_plain_name(node) || is_plain_call(node, is_plain_name)
}

/// Returns true for a name, a path such as `Self::LIMIT`, a field of one, a
/// reference to one, or a `*` dereference of one, such as `*done`.
fn is_plain_name(node: Node) -> bool {
    match node.kind() {
        "identifier" | "self" | "scoped_identifier" => true,
        "parenthesized_expression" => find_first_code_child(node).is_some_and(is_plain_name),
        "field_expression" => node.child_by_field_name("value").is_some_and(is_plain_name),
        "reference_expression" => node.child_by_field_name("value").is_some_and(is_plain_name),
        "unary_expression" => {
            let is_deref = node.child(0).is_some_and(|mark| mark.kind() == "*");
            let reads_plain = find_first_code_child(node).is_some_and(is_plain_name);
            is_deref && reads_plain
        }
        _ => false,
    }
}

/// Returns the first named child of `node` that is not a comment.
fn find_first_code_child(node: Node) -> Option<Node> {
    list_named_children(node)
        .into_iter()
        .find(|child| !child.is_extra())
}

/// Returns a function's name after the types, traits and modules around it,
/// as `name_code_below` names a comment above it, such as `Store::save`.
fn name_function(function: Node, source: &str) -> Option<String> {
    let mut names = vec![name_item(function, source)?];
    for outer in successors(function.parent(), Node::parent) {
        match outer.kind() {
            "block" => break,
            "impl_item" => names.push(read_impl_type(outer, source)?.to_string()),
            "mod_item" | "trait_item" => names.push(name_item(outer, source)?),
            _ => {}
        }
    }
    names.reverse();
    Some(names.join("::"))
}

/// Returns which name rules a function must meet. A method in
/// `impl Trait for Type` and `main` are skipped, since the trait or Rust
/// chose the name. A test, a constructor and a getter need no verb.
fn choose_name_check(function: Node, source: &str) -> NameCheck {
    let name = function
        .child_by_field_name("name")
        .map_or("", |name| &source[name.byte_range()]);
    let is_in_trait_impl = function
        .parent()
        .and_then(|list| list.parent())
        .is_some_and(|item| {
            item.kind() == "impl_item" && item.child_by_field_name("trait").is_some()
        });
    if is_in_trait_impl || name == "main" {
        return NameCheck::Skip;
    }
    let is_constructor = name == "new" || name.starts_with("new_") || name.starts_with("with_");
    if is_constructor || is_test_function(function, source) || is_getter(function, source) {
        NameCheck::WordCount
    } else {
        NameCheck::WordCountAndVerb
    }
}

/// Returns true when an attribute above the function ends in `test`, such
/// as `#[test]` or `#[tokio::test]`.
fn is_test_function(function: Node, source: &str) -> bool {
    successors(function.prev_named_sibling(), Node::prev_named_sibling)
        .take_while(|node| node.kind() == "attribute_item" || node.kind().ends_with("comment"))
        .filter(|node| node.kind() == "attribute_item")
        .filter_map(|item| item.named_child(0)?.named_child(0))
        .any(|path| {
            let path = &source[path.byte_range()];
            path.rsplit("::")
                .next()
                .is_some_and(|last| last.ends_with("test"))
        })
}

/// Returns true for a method whose code shows it is a getter. It takes only
/// `&self`, and its body is one expression that reads a field of `self`,
/// such as `&self.title` or `self.name.clone()`.
fn is_getter(function: Node, source: &str) -> bool {
    let (Some(parameters), Some(body)) = (
        function.child_by_field_name("parameters"),
        function.child_by_field_name("body"),
    ) else {
        return false;
    };
    let takes_shared_self = matches!(
        list_code(parameters).as_slice(),
        [only] if only.kind() == "self_parameter" && {
            let text = &source[only.byte_range()];
            text.starts_with('&') && !text.contains("mut")
        }
    );
    takes_shared_self
        && matches!(list_code(body).as_slice(), [only] if reads_self_field(*only, source))
}

/// Returns a node's named children other than comments.
fn list_code(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|child| !child.kind().ends_with("comment"))
        .collect()
}

/// Returns true for `self.title`, a reference or `*` copy of it, or the
/// field followed by `.clone()`, `.copied()`, `.cloned()` or an `as_` call
/// with no arguments, such as `self.name.as_str()`.
fn reads_self_field(expression: Node, source: &str) -> bool {
    let reads_value = |node: Node| {
        node.child_by_field_name("value")
            .is_some_and(|value| value.kind() == "self" || reads_self_field(value, source))
    };
    match expression.kind() {
        "field_expression" => reads_value(expression),
        "reference_expression" => expression
            .child_by_field_name("value")
            .is_some_and(|value| reads_self_field(value, source)),
        "unary_expression" => {
            source[expression.byte_range()].starts_with('*')
                && expression
                    .named_child(0)
                    .is_some_and(|value| reads_self_field(value, source))
        }
        "call_expression" => {
            let (Some(method), Some(arguments)) = (
                expression.child_by_field_name("function"),
                expression.child_by_field_name("arguments"),
            ) else {
                return false;
            };
            let Some(method_name) = method.child_by_field_name("field") else {
                return false;
            };
            let method_name = &source[method_name.byte_range()];
            method.kind() == "field_expression"
                && arguments.named_child_count() == 0
                && (["clone", "copied", "cloned"].contains(&method_name)
                    || method_name.starts_with("as_"))
                && reads_value(method)
        }
        _ => false,
    }
}

/// Returns the code blocks in doc comment lines, read as rustdoc reads them
/// after it removes the lines' shared indentation.
fn find_doc_test_blocks(bodies: &[String]) -> Vec<String> {
    let shared_indent = bodies
        .iter()
        .filter(|body| !body.is_empty())
        .map(|body| body.len() - body.trim_start().len())
        .min()
        .unwrap_or(0);
    let mut blocks = Vec::new();
    let mut fence: Option<Fence> = None;
    let mut indented: Vec<&str> = Vec::new();
    let mut in_paragraph = false;
    for body in bodies {
        let line = body.get(shared_indent..).unwrap_or("");
        if let Some(open) = &mut fence {
            open.lines.push(line);
            if open.is_closed_by(line) {
                if open.is_rust {
                    blocks.push(open.lines.join("\n"));
                }
                fence = None;
            }
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        // An indented line inside a paragraph only continues it.
        if indent >= 4 && !in_paragraph {
            indented.push(line);
            continue;
        }
        if line.is_empty() {
            if !indented.is_empty() {
                indented.push(line);
            }
            in_paragraph = false;
            continue;
        }
        if !indented.is_empty() {
            blocks.push(indented.join("\n").trim_end().to_owned());
            indented.clear();
        }
        fence = Fence::open(line);
        in_paragraph = fence.is_none() && !line.trim_start().starts_with('#');
    }
    // An unclosed fence runs to the end of the comment.
    if let Some(open) = fence
        && open.is_rust
    {
        blocks.push(open.lines.join("\n"));
    }
    if !indented.is_empty() {
        blocks.push(indented.join("\n").trim_end().to_owned());
    }
    blocks
}

/// Holds an open code fence, its mark, and the lines read so far.
struct Fence<'a> {
    mark: char,
    length: usize,
    is_rust: bool,
    lines: Vec<&'a str>,
}

impl<'a> Fence<'a> {
    /// Returns the fence `line` opens, or `None` when it opens none.
    fn open(line: &'a str) -> Option<Self> {
        let trimmed = line.trim_start();
        let mark = trimmed
            .chars()
            .next()
            .filter(|mark| ['`', '~'].contains(mark))?;
        let length = trimmed.len() - trimmed.trim_start_matches(mark).len();
        let info = &trimmed[length..];
        if line.len() - trimmed.len() >= 4 || length < 3 || (mark == '`' && info.contains('`')) {
            return None;
        }
        let words: Vec<&str> = info
            .split(|letter: char| letter == ',' || letter.is_whitespace())
            .filter(|word| !word.is_empty())
            .collect();
        // rustdoc reads a block as Rust unless every word names something else.
        let is_rust = words.is_empty() || words.iter().any(|word| is_rust_fence_word(word));
        Some(Self {
            mark,
            length,
            is_rust,
            lines: vec![line],
        })
    }

    /// Returns true when `line` closes this fence.
    fn is_closed_by(&self, line: &str) -> bool {
        let trimmed = line.trim_start();
        line.len() - trimmed.len() < 4
            && trimmed.len() >= self.length
            && trimmed.chars().all(|letter| letter == self.mark)
    }
}

/// Returns true for an info string word that makes rustdoc read a block as Rust.
fn is_rust_fence_word(word: &str) -> bool {
    RUST_FENCE_WORDS.contains(&word) || word.starts_with("edition") || word.starts_with("ignore-")
}

/// Returns true for `//!`, `/*! */` and `#![doc]`, which describe the
/// module they are in.
fn is_module_doc(comment: Node) -> bool {
    comment.kind() == "inner_attribute_item"
        || comment
            .named_child(0)
            .is_some_and(|marker| marker.kind() == "inner_doc_comment_marker")
}

/// Returns the item that starts where `code` does, past any attributes
/// above it.
fn find_item(code: Node) -> Option<Node> {
    let mut item = nodes_starting_at(code).last()?;
    while item.kind() == "attribute_item" {
        item = item.next_named_sibling()?;
    }
    Some(item)
}

/// Returns an item's name, or `impl` and its type for an `impl` block.
fn name_item(item: Node, source: &str) -> Option<String> {
    if item.kind() != "impl_item" {
        let name = item.child_by_field_name("name")?;
        return Some(source[name.byte_range()].to_string());
    }
    let type_name = read_impl_type(item, source)?;
    match item.child_by_field_name("trait") {
        Some(trait_name) => Some(format!(
            "impl {} for {type_name}",
            strip_generics(&source[trait_name.byte_range()])
        )),
        None => Some(format!("impl {type_name}")),
    }
}

/// Returns the type an `impl` block is for, without its generics.
fn read_impl_type<'source>(impl_item: Node, source: &'source str) -> Option<&'source str> {
    let type_node = impl_item.child_by_field_name("type")?;
    Some(strip_generics(&source[type_node.byte_range()]))
}

/// Returns a type's name without the `<...>` after it.
fn strip_generics(type_text: &str) -> &str {
    type_text
        .split_once('<')
        .map_or(type_text, |(name, _)| name)
}

/// Returns `ItemDoc` for `///`, `ModuleDoc` for `//!`, and `Line`
/// for `//`.
fn find_line_style(comment: Node) -> CommentStyle {
    // tree-sitter marks a doc comment with a child node after its `//`.
    match comment.named_child(0).map(|marker| marker.kind()) {
        Some("outer_doc_comment_marker") => CommentStyle::ItemDoc,
        Some("inner_doc_comment_marker") => CommentStyle::ModuleDoc,
        _ => CommentStyle::Line,
    }
}

/// Returns true for `#[doc = "..."]`, but not for a setting such as
/// `#[doc(hidden)]`.
fn is_doc_attribute(attribute_item: Node, source: &str) -> bool {
    let Some(attribute) = attribute_item.named_child(0) else {
        return false;
    };
    let Some(path) = attribute.named_child(0) else {
        return false;
    };
    &source[path.byte_range()] == "doc" && attribute.child_by_field_name("value").is_some()
}

/// Returns the marker that starts each line of a line comment.
fn find_line_marker(text: &str) -> &'static str {
    let text = text.trim_start();
    if text.starts_with("//!") {
        "//!"
    } else if text.starts_with("///") {
        "///"
    } else {
        "//"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod list_doc_tests {
        use super::*;

        /// `list_doc_tests` must list each block rustdoc reads as Rust, fenced or indented, and no other block.
        /// Otherwise a reword could change a doc test unchecked, or be refused over a block that is not code.
        #[test]
        fn lists_only_blocks_rustdoc_reads_as_rust() {
            let fence = |info: &str| {
                format!(
                    "/// Adds one.\n///\n/// ```{info}\n/// add(1);\n/// ```\n/// Returns two.\n"
                )
            };
            let block = |info: &str| format!("```{info}\nadd(1);\n```");
            let cases = [
                ("no-tag", fence(""), vec![block("")]),
                (
                    "rust-and-no-run",
                    fence("rust,no_run"),
                    vec![block("rust,no_run")],
                ),
                ("ignore", fence("ignore"), vec![block("ignore")]),
                ("edition", fence("edition2021"), vec![block("edition2021")]),
                ("text", fence("text"), vec![]),
                (
                    "indented",
                    "/// Adds one.\n///\n///     add(1);\n".to_owned(),
                    vec!["    add(1);".to_owned()],
                ),
                (
                    "paragraph-continuation",
                    "/// Adds\n///     one.\n".to_owned(),
                    vec![],
                ),
                ("line-comment", fence("").replace("///", "//"), vec![]),
            ];

            for (case, text, expected) in cases {
                assert_eq!(RustRules.list_doc_tests(&text), expected, "{case}");
            }
        }
    }
}
