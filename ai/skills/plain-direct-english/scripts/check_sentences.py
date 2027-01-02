"""Find filler words, signposting, hedges, offers, emojis and banned words.

Reads a draft message or doc from a file or stdin and prints one line
per problem, such as ``line 3: filler word "robust"``. Code blocks,
text in backticks and URLs are skipped, since a command, name or link
may need one of these words.

Example:
    python3 check_sentences.py draft.md
    python3 check_sentences.py < draft.md
"""

import argparse
import re
import sys
from collections.abc import Callable
from pathlib import Path
from typing import NamedTuple

FENCE_OPEN = re.compile(r"^\s*(`{3,}|~{3,})")
BACKTICKS = re.compile(r"`+")
URL = re.compile(r"https?://[A-Za-z0-9\-._~:/?#@!$&*+,;=%]+")
# Each rule's words, matched as whole words in any letter case.
WORDS = {
    "filler word": (
        r"comprehensive|robust|seamless(?:ly)?|leverag(?:e|es|ed|ing)"
        r"|ensur(?:e|es|ed|ing)"
    ),
    "signposting": (
        r"here(?:'s| is) a breakdown|below are the key|crucially|notably"
        r"|importantly|the core tension"
    ),
    "banned word": r"canonical|contracts?",
    "hedge": r"probably|perhaps|maybe|hopefully|I think|I believe|it seems",
    "closing offer or praise": (
        r"let me know|feel free|hope this helps|great question"
    ),
}
RULES = [
    (name, re.compile(rf"\b(?:{words})\b", re.IGNORECASE))
    for name, words in WORDS.items()
]
# Symbols and pictographs, and the dingbats that hold check marks and
# warning signs.
EMOJI = re.compile("[\U0001f000-\U0001faff\u2600-\u27bf]")


class Line(NamedTuple):
    """One line of the text, such as ``Line(4, "rm -rf build", True)``."""

    number: int
    text: str
    in_code: bool


Problem = tuple[int, str]


def find_problems(text: str) -> list[Problem]:
    """Return each sentence problem in text, in line order.

    Args:
        text: The message or doc to check.

    Returns:
        Pairs of line number and message, such as
        ``(3, 'hedge "probably"')``.
    """
    problems = []
    for line in number_lines(text):
        if line.in_code:
            continue
        prose = URL.sub(" ", strip_inline_code(line.text))
        for name, pattern in RULES:
            for match in pattern.finditer(prose):
                problems.append((line.number, f'{name} "{match.group()}"'))
        if EMOJI.search(prose):
            problems.append((line.number, "emoji"))
    return problems


def strip_inline_code(text: str) -> str:
    """Remove the inline code spans from one line of prose.

    As in Markdown, a span ends at the next run of exactly as many
    backticks as opened it, so a double-backtick span may hold a
    lone backtick. A run with no match stays in the line as text.

    Args:
        text: One prose line outside a fenced code block.

    Returns:
        The line with each matched code span replaced by one space.
    """
    parts: list[str] = []
    cursor = 0
    while cursor < len(text):
        opening = BACKTICKS.search(text, cursor)
        if opening is None:
            parts.append(text[cursor:])
            break
        parts.append(text[cursor : opening.start()])
        ticks = opening.group()
        closing = find_closing_ticks(text, opening.end(), len(ticks))
        if closing is None:
            parts.append(ticks)
            cursor = opening.end()
        else:
            parts.append(" ")
            cursor = closing
    return "".join(parts)


def find_closing_ticks(text: str, start: int, length: int) -> int | None:
    """Return the index after a matching run of backticks, or None.

    Args:
        text: The line being scanned.
        start: Index immediately after the opening backtick run.
        length: Exact number of backticks needed to close the span.

    Returns:
        End index of the matching run, or None when unclosed.
    """
    for match in BACKTICKS.finditer(text, start):
        if len(match.group()) == length:
            return match.end()
    return None


def number_lines(text: str) -> list[Line]:
    """Return text's lines with 1-based numbers, marking code block lines.

    Args:
        text: The message or doc.

    Returns:
        Every line, with the fence lines of a code block counted as
        code.
    """
    lines = []
    fence: tuple[str, int] | None = None
    for number, text_line in enumerate(text.splitlines(), start=1):
        if fence is None:
            fence = read_opening_fence(text_line)
            in_code = fence is not None
        else:
            in_code = True
            if closes_fence(text_line, *fence):
                fence = None
        lines.append(Line(number, text_line, in_code))
    return lines


def read_opening_fence(text_line: str) -> tuple[str, int] | None:
    """Return the opening fence character and length, or None.

    A backtick line with another backtick in its rest is inline code,
    such as triple backticks around a word, not a fenced block.

    Args:
        text_line: One line outside a fenced code block.

    Returns:
        A pair of fence character and length, or None when the line
        does not open a fenced block.
    """
    match = FENCE_OPEN.match(text_line)
    if match is None:
        return None
    marker = match.group(1)
    is_backtick = marker[0] == "`"
    has_inner_tick = "`" in text_line[match.end() :]
    if is_backtick and has_inner_tick:
        return None
    return marker[0], len(marker)


def closes_fence(text_line: str, fence_char: str, fence_len: int) -> bool:
    """Report whether text_line closes an open fenced code block.

    Args:
        text_line: One line inside an open fenced block.
        fence_char: Opening fence character, backtick or tilde.
        fence_len: Number of characters in the opening fence.

    Returns:
        True when the line holds only fence_char repeated at least
        fence_len times.
    """
    stripped = text_line.strip()
    has_enough = len(stripped) >= fence_len
    matches_char = stripped == fence_char * len(stripped)
    return has_enough and matches_char


def run(find: Callable[[str], list[Problem]], description: str) -> int:
    """Check the file named on the command line, or stdin, with find.

    Args:
        find: Returns the problems in a text.
        description: The command's help text.

    Returns:
        0 when find reports nothing, 1 when it reports a problem, and
        2 when the file cannot be read.
    """
    parser = argparse.ArgumentParser(description=description)
    parser.add_argument(
        "file", nargs="?", type=Path, help="text to check; stdin when left out"
    )
    args = parser.parse_args()
    try:
        text = args.file.read_text() if args.file else sys.stdin.read()
    except OSError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    problems = find(text)
    for number, message in problems:
        print(f"line {number}: {message}")
    return 1 if problems else 0


def main() -> int:
    """Check a draft's sentences and print each problem.

    Returns:
        The exit code from ``run``.
    """
    return run(find_problems, __doc__.splitlines()[0])


if __name__ == "__main__":
    raise SystemExit(main())
