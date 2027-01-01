//! This module splits each `if`, `while` and ternary condition into the parts
//! that `&&`, `||`, `and` or `or` join, and lists the parts that need a name
//! before the condition. Each language says how its syntax tree reads. Read the
//! `list_long_conditions(root, source, find_condition, read_part)` function to
//! understand the module.

use std::collections::BTreeSet;

use tree_sitter::Node;

use crate::shared::comments::LongCondition;

/// Says what one node of a condition is, as its language reads it. `Joins`
/// holds the parts that `&&`, `||`, `and`, `or`, parentheses or a Rust `let`
/// chain join. `Named` marks a plain name, a field, a call whose function and
/// arguments are plain names or fields, or the negation or dereference of one.
/// `Binds` holds the names a Rust `let` or a Python `:=` binds, since no code
/// before the condition can name a part that reads them. `Unnamed` marks any
/// other call, comparison or computation.
pub(super) enum PartShape<'tree> {
    Joins(Vec<Node<'tree>>),
    Named,
    Binds(Vec<String>),
    Unnamed,
}

/// Returns each long condition below `root` that has a part with no name.
/// `find_condition` returns the condition a node holds, such as an `if`
/// statement's, and `read_part` says what one node of a condition is.
pub(super) fn list_long_conditions<'tree>(
    root: Node<'tree>,
    source: &str,
    find_condition: fn(Node<'tree>) -> Option<Node<'tree>>,
    read_part: fn(Node<'tree>, &str) -> PartShape<'tree>,
) -> Vec<LongCondition> {
    let mut found = Vec::new();
    let mut nodes = vec![root];
    while let Some(node) = nodes.pop() {
        if let Some(condition) = find_condition(node) {
            found.extend(read_long_condition(condition, source, read_part));
        }
        let mut cursor = node.walk();
        nodes.extend(node.named_children(&mut cursor));
    }
    found
}

/// Returns true for a call whose function and arguments are each a plain name
/// or a field, as `is_plain` reads them, such as `is_ready(job)`. A small
/// function names a part this way when the part must not run early.
pub(super) fn is_plain_call(node: Node, is_plain: fn(Node) -> bool) -> bool {
    let callee = node.child_by_field_name("function");
    let arguments = node
        .child_by_field_name("arguments")
        .map(list_named_children);
    let Some((callee, arguments)) = callee.zip(arguments) else {
        return false;
    };
    let has_plain_arguments = arguments
        .into_iter()
        .filter(|argument| !argument.is_extra())
        .all(is_plain);
    is_plain(callee) && has_plain_arguments
}

/// Returns a node's named children, such as the two sides of `a && b`.
pub(super) fn list_named_children(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

/// Returns the text of each identifier in `node` and below it, leaving out
/// Python attribute and keyword-argument names and Rust scoped paths.
fn list_identifiers<'source>(node: Node, source: &'source str) -> Vec<&'source str> {
    let mut found = Vec::new();
    let mut nodes = vec![node];
    while let Some(node) = nodes.pop() {
        // A Rust scoped path such as `Store::new` never refers to a local binding.
        if node.kind() == "scoped_identifier" {
            continue;
        }
        if node.kind() == "identifier" {
            found.push(&source[node.byte_range()]);
        }
        let non_variable = match node.kind() {
            "attribute" => node.child_by_field_name("attribute"),
            "keyword_argument" => node.child_by_field_name("name"),
            _ => None,
        };
        let mut cursor = node.walk();
        nodes.extend(
            node.named_children(&mut cursor)
                .filter(|child| Some(*child) != non_variable),
        );
    }
    found
}

/// Returns the condition with the parts to name before it, or `None` when it
/// joins fewer than two parts or no part needs a name.
fn read_long_condition<'tree>(
    condition: Node<'tree>,
    source: &str,
    read_part: fn(Node<'tree>, &str) -> PartShape<'tree>,
) -> Option<LongCondition> {
    let mut part_count = 0;
    let mut unnamed_parts = Vec::new();
    let mut bound = BTreeSet::new();
    let mut pending = vec![condition];
    while let Some(node) = pending.pop() {
        match read_part(node, source) {
            // A comment between two parts is no part.
            PartShape::Joins(parts) => {
                pending.extend(parts.into_iter().rev().filter(|part| !part.is_extra()));
            }
            PartShape::Named => part_count += 1,
            PartShape::Binds(names) => {
                part_count += 1;
                bound.extend(names);
            }
            PartShape::Unnamed => {
                part_count += 1;
                // Only names bound to the left of this part are in scope here.
                let uses_bound = list_identifiers(node, source)
                    .iter()
                    .any(|name| bound.contains(*name));
                if !uses_bound {
                    unnamed_parts.push(join_words(&source[node.byte_range()]));
                }
            }
        }
    }
    let is_long = part_count >= 2;
    let is_all_named = unnamed_parts.is_empty();
    if !is_long || is_all_named {
        return None;
    }
    Some(LongCondition {
        line: condition.start_position().row + 1,
        end_line: condition.end_position().row + 1,
        text: join_words(&source[condition.byte_range()]),
        unnamed_parts,
    })
}

/// Returns `text` with each run of spaces and line ends as one space.
fn join_words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
