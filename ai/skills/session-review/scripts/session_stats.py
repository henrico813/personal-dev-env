"""Print the numbers a session review starts from.

Reads one session of any agent program through ``hub transcript``,
read-only, and prints about thirty plain lines. Read ``report_session``
first. ``--context`` prints one line instead, from ``describe_context``,
which the ``pde-context`` command runs. ``--before-compaction`` prints
the user's messages from before the last compaction, for
``conclude-session``.

Example:
    python3 ~/.agents/skills/session-review/scripts/session_stats.py
    python3 session_stats.py --session ses_abc123
    python3 session_stats.py --context
"""

import argparse
import json
import re
import sys
from collections import Counter
from pathlib import Path

from prices import ListPrices, load_models, describe_missing_models
from session_source import HubError, read_step_usage, read_transcript
from usage_cost import describe_cost, describe_rates

SKILLS = Path.home() / ".agents/skills"
# Agents hand the rest of their work to a new session above this context.
HANDOFF_LEVEL = 150_000
# A successful read prints the skill's unindented frontmatter, maybe after a
# line number from the read tool or cat -n. Skill tool output starts with its
# tag, so a tag quoted inside other output does not count.
SKILL_LOAD = re.compile(
    r"^(?:\s*\d+(?::\s|\t))?name: ([\w-]+)\s*$"
    r'|^<skill_content name="([\w-]+)"',
    re.M,
)
REPEATS_SHOWN = 5
SUBAGENTS_SHOWN = 5
CARRIED_SHOWN = 5
# Each message --before-compaction prints is cut to this many characters.
EARLY_MESSAGE_CHARS = 200


def report_session(transcript: dict) -> list[str]:
    """Build the review lines for one session and its direct subagents.

    Args:
        transcript: The session as ``hub transcript`` prints it.

    Returns:
        The lines to print.
    """
    entries = transcript["entries"]
    steps = [entry for entry in entries if entry["kind"] == "reply"]
    totals: Counter[str] = Counter()
    for step in steps:
        totals.update(step["tokens"])
    uncached, read, write = (
        totals["input"],
        totals["cache_read"],
        totals["cache_write"],
    )
    output, reasoning = totals["output"], totals["reasoning"]
    times = [entry["at_ms"] for entry in entries]
    span = max(times) - min(times) if times else 0
    users = sum(entry["kind"] == "user" for entry in entries)
    zero = sum(count_context_tokens(step) == 0 for step in steps)
    prices = ListPrices()
    newest = steps[-1] if steps else {}
    subagent_steps = [
        reply
        for subagent in transcript["subagents"]
        for reply in subagent["replies"]
    ]
    title = transcript["title"] or ""
    return [
        f"session {transcript['session']} {title}".rstrip(),
        f"model {format_model(newest)}",
        f"minutes open {span // 60000}",
        f"tokens read {uncached + read + write:,} (cache read {read:,},"
        f" cache write {write:,}, uncached {uncached:,})",
        f"tokens written {output + reasoning:,} (output {output:,},"
        f" reasoning {reasoning:,})",
        describe_cost([read_step_usage(step) for step in steps], prices)
        + describe_missing_models(),
        describe_rates(
            newest.get("provider") or "?",
            newest.get("model") or "?",
            prices,
        ),
        f"user messages {users}, model steps {len(steps)},"
        f" steps logged with zero tokens {zero}",
        describe_peak(steps),
        describe_compactions(entries),
        describe_skills(steps),
        "subagents "
        + describe_cost(
            [read_step_usage(step) for step in subagent_steps], prices
        ),
        *describe_subagents(transcript["subagents"]),
        *describe_repeats(steps),
        *describe_carry(entries),
    ]


def describe_context(transcript: dict) -> str:
    """Describe the session's context and its share of the window.

    The context is the program's own count, which ``hub transcript``
    gives, and the window is the newest step's model's.

    Args:
        transcript: The session as ``hub transcript`` prints it.

    Returns:
        A line such as ``250k of 1M (25%), above the 150k handoff
        level``.
    """
    context = transcript["context_tokens"] or 0
    steps = [e for e in transcript["entries"] if e["kind"] == "reply"]
    window = find_context_window(steps[-1] if steps else {})
    line = format_tokens(context)
    if window:
        share = round(context * 100 / window)
        line += f" of {format_tokens(window)} ({share}%)"
    else:
        line += ", window unknown" + describe_missing_models()
    if context > HANDOFF_LEVEL:
        line += f", above the {format_tokens(HANDOFF_LEVEL)} handoff level"
    return line


def list_early_messages(entries: list[dict]) -> list[str]:
    """List the user's messages from before the last compaction.

    The agent's context lost them at that compaction, so
    ``conclude-session`` reads them for the user's earlier corrections.

    Args:
        entries: A transcript's entries.

    Returns:
        One line per message, its sequence number then its text on one
        line, cut to ``EARLY_MESSAGE_CHARS``. An empty list without a
        compaction.
    """
    compactions = [e["seq"] for e in entries if e["kind"] == "compaction"]
    if not compactions:
        return []
    return [
        f"{entry['seq']} "
        + entry["text"].replace("\n", " ")[:EARLY_MESSAGE_CHARS]
        for entry in entries
        if entry["kind"] == "user" and entry["seq"] < max(compactions)
    ]


def count_context_tokens(step: dict) -> int:
    """Return the tokens a model step read, or 0 when none were logged.

    Args:
        step: One reply of a transcript.

    Returns:
        Uncached input plus cache reads and writes.
    """
    tokens = step["tokens"]
    return tokens["input"] + tokens["cache_read"] + tokens["cache_write"]


def list_trusted_sizes(steps: list[dict]) -> list[tuple[int, int]]:
    """Return the context of each step whose token count can be trusted.

    The claude-code provider logs some steps with zero tokens and adds
    them to the next step, so that next step can read twice the real
    context. Zero steps and the steps right after them are left out.

    Args:
        steps: The replies of a transcript, in order.

    Returns:
        Sequence number and context tokens of each step kept, in order.
    """
    sizes, after_zero = [], False
    for step in steps:
        size = count_context_tokens(step)
        if size and not after_zero:
            sizes.append((step["seq"], size))
        after_zero = size == 0
    return sizes


def describe_peak(steps: list[dict]) -> str:
    """Describe the largest context one model step read.

    Args:
        steps: The replies of a transcript, in order.

    Returns:
        One line with the approximate peak and the step's sequence
        number.
    """
    sizes = list_trusted_sizes(steps)
    if not sizes:
        return "peak context none"
    peak_seq, peak = max(sizes, key=lambda item: item[1])
    return f"peak context about {peak:,} tokens at seq {peak_seq}"


def describe_compactions(entries: list[dict]) -> str:
    """List each compaction with its sequence number and reason.

    Args:
        entries: A transcript's entries.

    Returns:
        One line with the count and each compaction.
    """
    found = [
        f"seq {entry['seq']} {entry['reason'] or 'unknown'}"
        for entry in entries
        if entry["kind"] == "compaction"
    ]
    return f"compactions {len(found)}" + (
        f" ({', '.join(found)})" if found else ""
    )


def find_skill_loads(output: str) -> list[str]:
    """Return the installed skills a tool's output shows were loaded.

    The skill tool's ``<skill_content name="create-plan">`` and a read
    of ``create-plan/SKILL.md`` both give ``["create-plan"]``.

    Args:
        output: Text a tool call returned.

    Returns:
        Skill names in the order they appear, installed skills only.
    """
    names = (match[1] or match[2] for match in SKILL_LOAD.finditer(output))
    return [name for name in names if (SKILLS / name / "SKILL.md").is_file()]


def describe_skills(steps: list[dict]) -> str:
    """List each skill loaded and the step that first loaded it.

    Args:
        steps: The replies of a transcript, in order.

    Returns:
        One line naming each skill with its first sequence number.
    """
    first: dict[str, int] = {}
    for step in steps:
        for call in step["tools"]:
            for skill in find_skill_loads(call["output"]):
                first.setdefault(skill, step["seq"])
    loaded = ", ".join(f"{skill} (seq {seq})" for skill, seq in first.items())
    return f"skills loaded {loaded or 'none'}"


def describe_subagents(subagents: list[dict]) -> list[str]:
    """Sum direct subagents by model and list the largest few.

    Some sessions start hundreds of subagents, so the script prints one
    line per model and only the subagents that read the most tokens.
    A subagent's model is its newest reply's.

    Args:
        subagents: The subagents of a transcript.

    Returns:
        A count line, one line per model, then the largest subagents
        and how many more there are.
    """
    rows = []
    for subagent in subagents:
        replies = subagent["replies"]
        read = sum(count_context_tokens(reply) for reply in replies)
        written = sum(
            reply["tokens"]["output"] + reply["tokens"]["reasoning"]
            for reply in replies
        )
        model = format_model(replies[-1] if replies else {})
        rows.append((subagent["id"], model, subagent["title"], read, written))
    rows.sort(key=lambda row: (-row[3], row[0]))
    if not rows:
        return ["subagents 0"]
    models: dict[str, list[int]] = {}
    for _, model, _, read, written in rows:
        totals = models.setdefault(model, [0, 0, 0])
        totals[0] += 1
        totals[1] += read
        totals[2] += written
    lines = [f"subagents {len(rows)}"]
    for model, (count, read, written) in sorted(
        models.items(), key=lambda item: -item[1][1]
    ):
        lines.append(
            f"  {model} count {count} read {read:,} written {written:,}"
        )
    lines.append("largest subagents by tokens read")
    for child, model, title, read, written in rows[:SUBAGENTS_SHOWN]:
        lines.append(
            f"  {child} {model} read {read:,}"
            f" written {written:,} {(title or '')[:60]}"
        )
    if len(rows) > SUBAGENTS_SHOWN:
        lines.append(f"  {len(rows) - SUBAGENTS_SHOWN} more")
    return lines


def describe_repeats(steps: list[dict]) -> list[str]:
    """List shell commands run more than once with the same full text.

    Args:
        steps: The replies of a transcript, in order.

    Returns:
        A count line, then the most repeated commands, first line only.
    """
    counts = Counter(
        command
        for step in steps
        for call in step["tools"]
        if isinstance(command := read_input(call).get("command"), str)
    )
    repeats = [(n, cmd) for cmd, n in counts.most_common() if n > 1]
    shown = [
        f"  {n}x {cmd.splitlines()[0][:100]}"
        for n, cmd in repeats[:REPEATS_SHOWN]
    ]
    return [f"repeated commands {len(repeats)}", *shown]


def describe_carry(entries: list[dict]) -> list[str]:
    """Sum the carry of each tool and list the calls carried most.

    A call's carry is its tokens times the later model steps that read
    it again before the next compaction. Steps logged with zero tokens
    do not count. Tokens are characters divided by 4, which undercounts
    tool output, so carry is a low estimate.

    Args:
        entries: A transcript's entries.

    Returns:
        A heading with one line per tool, most carry first, then a
        heading with the calls that have the most carry.
    """
    tools: dict[str, list[int]] = {}
    calls = []
    # Walk backwards so each step knows how many later steps read it.
    later = 0
    for step in reversed(entries):
        if step["kind"] == "compaction":
            later = 0
        if step["kind"] != "reply":
            continue
        for call in step["tools"]:
            given = read_input(call)
            tokens = len(call["output"]) // 4 + len(json.dumps(given)) // 4
            name = call["name"]
            totals = tools.setdefault(name, [0, 0, 0])
            totals[0] += 1
            totals[1] += tokens
            totals[2] += tokens * later
            label = str(
                given.get("command")
                or given.get("path")
                or given.get("id")
                or ""
            ).partition("\n")[0][:100]
            calls.append(
                (tokens * later, tokens, later, step["seq"], name, label)
            )
        later += count_context_tokens(step) > 0
    lines = ["carry by tool"]
    for name, (count, tokens, carry) in sorted(
        tools.items(), key=lambda item: (-item[1][2], item[0])
    ):
        lines.append(
            f"  {name} calls {count} tokens {tokens:,} carry {carry:,}"
        )
    lines.append("largest carried outputs")
    calls.sort(key=lambda call: (-call[0], call[3]))
    for carry, tokens, later, seq, name, label in calls[:CARRIED_SHOWN]:
        lines.append(
            f"  carry {carry:,} tokens {tokens:,} later steps {later}"
            f" seq {seq} {name} {label}".rstrip()
        )
    return lines


def read_input(call: dict) -> dict:
    """Return a tool call's arguments, or an empty dict when it has none.

    Args:
        call: One tool call of a reply.

    Returns:
        The arguments, such as ``{"command": "ls"}``.
    """
    given = call["input"]
    return given if isinstance(given, dict) else {}


def format_model(step: dict) -> str:
    """Return a step's model as ``provider/model``.

    Args:
        step: One reply, or an empty dict when there is none.

    Returns:
        Such as ``claude-code/claude-opus-5-5[1m]``, or ``unknown``.
    """
    if not step:
        return "unknown"
    return f"{step['provider']}/{step['model']}"


def find_context_window(step: dict) -> int | None:
    """Return a step's context window from OpenCode's model list.

    The claude-code provider is not in the list, and its IDs add a
    suffix such as ``[1m]``. So when the exact ID is missing, the lookup
    tries the ID without the suffix, under the step's provider first.

    Args:
        step: One reply, or an empty dict when there is none.

    Returns:
        The window in tokens, or None when the list or model is missing.
    """
    providers = load_models()
    if not step or not providers:
        return None
    own = providers.get(step["provider"]) or {}
    bare = step["model"].split("[")[0]
    candidates = [
        (provider.get("models") or {}).get(model_id)
        for model_id in (step["model"], bare)
        for provider in [own, *providers.values()]
    ]
    found = next((entry for entry in candidates if entry), {})
    return (found.get("limit") or {}).get("context")


def format_tokens(count: int) -> str:
    """Return a token count rounded for reading, such as ``245k`` or ``1M``.

    Args:
        count: Number of tokens.

    Returns:
        Thousands below a million, else millions to three digits.
    """
    if count >= 1_000_000:
        return f"{count / 1_000_000:.3g}M"
    return f"{round(count / 1000)}k"


def main() -> None:
    """Print the review lines, or exit 1 with a reason on stderr."""
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--session",
        help="session ID as hub transcript --session takes it;"
        " defaults to this session",
    )
    parser.add_argument(
        "--program",
        help="the session's program, such as pi, when its ID's shape"
        " cannot tell it",
    )
    shown = parser.add_mutually_exclusive_group()
    shown.add_argument(
        "--context",
        action="store_true",
        help="print only the latest context and its share of the window",
    )
    shown.add_argument(
        "--before-compaction",
        action="store_true",
        help="print the user's messages from before the last compaction",
    )
    args = parser.parse_args()
    try:
        transcript = read_transcript(args.session, args.program)
    except HubError as error:
        sys.exit(str(error))
    if args.context:
        lines = [describe_context(transcript)]
    elif args.before_compaction:
        lines = list_early_messages(transcript["entries"])
    else:
        lines = report_session(transcript)
    if lines:
        print("\n".join(lines))


if __name__ == "__main__":
    main()
