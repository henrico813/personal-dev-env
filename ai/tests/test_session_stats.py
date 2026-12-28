"""Behavior tests for the session-review skill's stats script."""

import json
import os
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "ai/skills/session-review/scripts/session_stats.py"


def make_hub(home: Path, stdout: str, stderr: str = "", code: int = 0) -> None:
    """A stand-in ``hub`` in ``home/bin`` that saves its arguments.

    It prints ``stdout`` and ``stderr`` and exits with ``code``, as the
    real ``hub`` does for a transcript or a failed read.
    """
    folder = home / "bin"
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "hub.out").write_text(stdout)
    (folder / "hub.err").write_text(stderr)
    script = folder / "hub"
    script.write_text(
        "#!/bin/sh\n"
        f"printf '%s\\n' \"$@\" > '{folder}/hub.args'\n"
        f"cat '{folder}/hub.out'\n"
        f"cat '{folder}/hub.err' >&2\n"
        f"exit {code}\n"
    )
    script.chmod(0o755)


def make_transcript(
    home: Path,
    entries: list[dict],
    subagents: tuple[tuple[str, int], ...] = (("opus", 4),),
    context: int | None = None,
) -> None:
    """Make ``hub`` print session ``ses_main`` with these entries.

    Args:
        home: Folder that stands in for the home folder.
        entries: Each entry without its ``seq``, which counts from 1.
        subagents: Model and cache reads of each subagent's one reply,
            named ``ses_sub1``, ``ses_sub2`` and so on.
        context: The context ``hub`` counts for the session.
    """
    numbered = [entry | {"seq": seq} for seq, entry in enumerate(entries, 1)]
    transcript = {
        "program": "opencode",
        "session": "ses_main",
        "context_tokens": context,
        "title": "Main",
        "entries": numbered,
        "subagents": [
            {
                "id": f"ses_sub{n}",
                "title": f"Sub {n}",
                "replies": [make_reply(read, model=model, written=(2, 3))],
            }
            for n, (model, read) in enumerate(subagents, 1)
        ],
    }
    make_hub(home, json.dumps(transcript) + "\n")


def make_models(home: Path) -> None:
    """OpenCode's model list, with a window and prices for ``opus``."""
    path = home / ".cache/opencode/models.json"
    path.parent.mkdir(parents=True)
    cost = {"input": 5, "output": 25, "cache_read": 0.5, "cache_write": 6.25}
    opus = {"limit": {"context": 1_000_000}, "cost": cost}
    path.write_text(json.dumps({"anthropic": {"models": {"opus": opus}}}))


def make_reply(
    context: int,
    *calls: dict,
    model: str = "opus",
    provider: str = "test",
    written: tuple[int, int] = (0, 0),
) -> dict:
    """A reply that read ``context`` tokens, wrote output and reasoning.

    Cache reads hold the context, except that a reply which also wrote
    gets 1 uncached and 5 cache writes, as the subagents here do.
    """
    output, reasoning = written
    tokens = {
        "input": 1 if output else 0,
        "output": output,
        "reasoning": reasoning,
        "cache_read": context,
        "cache_write": 5 if output else 0,
    }
    return {
        "kind": "reply",
        "at_ms": 0,
        "provider": provider,
        "model": model,
        "tokens": tokens,
        "tools": list(calls),
    }


def make_call(
    command: str = "", output: str = "", name: str = "shell", path: str = ""
) -> dict:
    """A tool call as ``hub transcript`` prints it, after it finished."""
    given = {"command": command, "path": path}
    arguments = {key: value for key, value in given.items() if value}
    return {"name": name, "input": arguments, "output": output}


def make_writes(model: str, provider: str) -> dict:
    """A reply that wrote one million tokens to the cache."""
    reply = make_reply(0, model=model, provider=provider)
    reply["tokens"]["cache_write"] = 1_000_000
    return reply


def find_line(lines: list[str], opening: str) -> str:
    """The one output line that starts with ``opening``."""
    found = [line for line in lines if line.startswith(opening)]
    assert len(found) == 1, (opening, lines)
    return found[0]


def run_stats(home: Path, *args: str) -> subprocess.CompletedProcess[str]:
    """Run the script with ``home`` as the home folder.

    ``home/bin`` comes first on ``PATH``, so the script finds the
    stand-in ``hub`` when a test made one.

    Args:
        home: Folder that stands in for the home folder.
        args: Options for the script.

    Returns:
        The finished process with captured output.
    """
    path = f"{home / 'bin'}{os.pathsep}/usr/bin{os.pathsep}/bin"
    env = os.environ | {"HOME": str(home), "PATH": path}
    return subprocess.run(
        [sys.executable, str(SCRIPT), *args],
        env=env,
        capture_output=True,
        text=True,
    )


class TestSessionLookup:
    """Finding the session to report on."""

    @pytest.mark.parametrize(
        "args,hub_args",
        [
            pytest.param([], ["transcript"], id="own-session"),
            pytest.param(
                ["--session", "ses_sub1"],
                ["transcript", "--session", "ses_sub1"],
                id="named-session",
            ),
            pytest.param(
                ["--session", "/x/hub.jsonl", "--program", "pi"],
                ["transcript", "--session", "/x/hub.jsonl", "--program", "pi"],
                id="named-program",
            ),
        ],
    )
    def test_session_option_reaches_hub(
        self, tmp_path: Path, args: list[str], hub_args: list[str]
    ) -> None:
        """Ask ``hub`` for ``--session`` when given, else for this session.

        In a subagent the review must name its parent, or it measures
        the wrong session. Without a name, ``hub`` finds the session
        the script runs in, in any agent program. ``--program`` goes
        along, since a review handoff names the program too.
        """
        make_transcript(tmp_path, [])

        run_stats(tmp_path, *args)

        saved = (tmp_path / "bin/hub.args").read_text().splitlines()
        assert saved == hub_args

    @pytest.mark.parametrize(
        "make,error",
        [
            pytest.param(False, "hub is not installed", id="no-hub"),
            pytest.param(
                True, "no OpenCode session ses_gone", id="unknown-session"
            ),
        ],
    )
    def test_missing_data_fails_with_reason(
        self, tmp_path: Path, make: bool, error: str
    ) -> None:
        """Exit 1 with a reason when there is nothing to read.

        The skill tells the agent to review from the conversation alone
        when the script fails, so a failure must never look like a
        session with zero tokens.
        """
        if make:
            reason = "hub: no OpenCode session ses_gone on this machine\n"
            make_hub(tmp_path, "", reason, code=1)

        result = run_stats(tmp_path)

        assert result.returncode == 1
        assert error in result.stderr
        assert result.stdout == ""


class TestReportLines:
    """The numbers the review judges from."""

    def test_zero_steps_count_but_skip_peak(self, tmp_path: Path) -> None:
        """Count zero-token steps but leave the next step out of the peak.

        The claude-code provider logs some steps with zero tokens and
        adds them to the next one, which then shows about twice the real
        context. Counting it would make the review chase a peak that
        never happened, while dropping the step would hide a real model
        call.
        """
        make_transcript(
            tmp_path,
            [
                make_reply(100_000),
                make_reply(0),
                make_reply(250_000),
                make_reply(120_000),
            ],
        )

        lines = run_stats(tmp_path).stdout.splitlines()

        assert find_line(lines, "user messages").endswith(
            "model steps 4, steps logged with zero tokens 1"
        )
        assert find_line(lines, "peak context") == (
            "peak context about 120,000 tokens at seq 4"
        )

    def test_cost_prices_writes_and_names_unpriced(
        self, tmp_path: Path
    ) -> None:
        """Price cache writes at their own rate, and name unpriced models.

        Cache writes are most of a session's cost, so pricing them as
        cheap reads would rank the wrong proposals first. A cloud model
        with no price must be named with its tokens, so the reader sees
        how much the total leaves out.
        """
        make_models(tmp_path)
        make_transcript(
            tmp_path,
            [
                make_writes("opus", "anthropic"),
                make_writes("opus", "newcloud"),
            ],
        )

        lines = run_stats(tmp_path).stdout.splitlines()

        assert find_line(lines, "list-price cost") == (
            "list-price cost $6.25 (cache write $6.25, cache read $0.00,"
            " uncached $0.00, output $0.00),"
            " unpriced newcloud/opus tokens 1,000,000"
        )

    @pytest.mark.parametrize(
        ("model", "provider", "expected"),
        [
            pytest.param(
                "claude-fable-5-2[1m]",
                "claude-code",
                "list-price cost $10.00 (cache write $10.00,"
                " cache read $0.00, uncached $0.00, output $0.00)",
                id="listed-price",
            ),
            pytest.param(
                "qwen3.8",
                "goog",
                "list-price cost $0.00 (cache write $0.00,"
                " cache read $0.00, uncached $0.00, output $0.00)",
                id="local-free",
            ),
        ],
    )
    def test_cost_prices_models_missing_from_list(
        self, tmp_path: Path, model: str, provider: str, expected: str
    ) -> None:
        """Price models that models.json lacks: listed ones and local ones.

        OpenCode's list can lag new models, and local models cost
        nothing. Without these, a day's costliest model drops out of
        the total, or a free one shows as unpriced.
        """
        make_models(tmp_path)
        make_transcript(tmp_path, [make_writes(model, provider)])

        lines = run_stats(tmp_path).stdout.splitlines()

        assert find_line(lines, "list-price cost") == expected

    @pytest.mark.parametrize(
        ("model", "provider"),
        [
            pytest.param("opus[1m]", "claude-code", id="opencode"),
            pytest.param("opus", "claude-bridge", id="pi"),
        ],
    )
    def test_claude_steps_use_anthropic_price(
        self, tmp_path: Path, model: str, provider: str
    ) -> None:
        """Price Claude steps of OpenCode and Pi at Anthropic's list price.

        Most sessions run Claude through claude-code in OpenCode or
        claude-bridge in Pi, which models.json does not price, and
        claude-code's IDs add a suffix such as ``[1m]``. Without the
        fallback, those sessions would show every step as unpriced.
        """
        make_models(tmp_path)
        make_transcript(tmp_path, [make_writes(model, provider)])

        lines = run_stats(tmp_path).stdout.splitlines()

        assert find_line(lines, "list-price cost") == (
            "list-price cost $6.25 (cache write $6.25, cache read $0.00,"
            " uncached $0.00, output $0.00)"
        )

    def test_cost_names_missing_model_list(self, tmp_path: Path) -> None:
        """Name the missing model list on the cost line.

        Every program's prices come from OpenCode's model list, so
        without it most steps are unpriced. The line must say why,
        or the cost looks like a real total.
        """
        make_transcript(tmp_path, [make_writes("opus", "claude-bridge")])

        lines = run_stats(tmp_path).stdout.splitlines()

        models = tmp_path / ".cache/opencode/models.json"
        assert find_line(lines, "list-price cost").endswith(
            f", no model list at {models}"
        )

    def test_tokens_read_and_compactions_lines(self, tmp_path: Path) -> None:
        """Count cache writes in tokens read, and list each compaction.

        Cache writes are tokens the model read in full, so leaving them
        out understates what a session cost. Compactions mark where a
        session lost its context, which the review needs to explain a
        jump in reads. Pi saves no reason for a compaction.
        """
        make_transcript(
            tmp_path,
            [
                make_reply(4, written=(2, 3)),
                {"kind": "compaction", "at_ms": 0, "reason": "auto"},
                {"kind": "compaction", "at_ms": 0, "reason": None},
            ],
        )

        lines = run_stats(tmp_path).stdout.splitlines()

        assert find_line(lines, "tokens read") == (
            "tokens read 10 (cache read 4, cache write 5, uncached 1)"
        )
        assert find_line(lines, "compactions") == (
            "compactions 2 (seq 2 auto, seq 3 unknown)"
        )

    def test_skills_listed_once_from_first_load(self, tmp_path: Path) -> None:
        """List each installed skill once, at the step that first loaded it.

        Agents load skills through the skill tool or by reading
        SKILL.md, and the review needs to know when each skill first
        came in. A name that is not an installed skill, such as another
        file's frontmatter, is left out, and so is a skill tag quoted in
        the middle of other output, such as a test file being read.
        """
        for name in ("create-plan", "python-development", "review-plan"):
            skill = tmp_path / ".agents/skills" / name / "SKILL.md"
            skill.parent.mkdir(parents=True)
            skill.touch()
        make_transcript(
            tmp_path,
            [
                {"kind": "user", "at_ms": 0, "text": "plan it"},
                make_reply(
                    1, make_call(output='<skill_content name="create-plan">')
                ),
                make_reply(1, make_call(output="2: name: notes-template")),
                make_reply(
                    1,
                    make_call(
                        output="x = '<skill_content name=\"review-plan\">'"
                    ),
                ),
                make_reply(
                    1, make_call(output="1: ---\n2: name: python-development")
                ),
                make_reply(
                    1, make_call(output='<skill_content name="create-plan">')
                ),
            ],
        )

        lines = run_stats(tmp_path).stdout.splitlines()

        assert find_line(lines, "skills loaded") == (
            "skills loaded create-plan (seq 2), python-development (seq 5)"
        )

    def test_subagents_grouped_by_model_and_capped(
        self, tmp_path: Path
    ) -> None:
        """Sum subagents by model and list only the five largest.

        Some sessions start hundreds of subagents, and one line each
        made the output hundreds of lines long, which costs the review
        the tokens the script exists to save.
        """
        opus = tuple(("opus", read) for read in (10, 20, 30, 40, 50, 60))
        make_transcript(tmp_path, [], subagents=opus + (("qwen", 1000),))

        lines = run_stats(tmp_path).stdout.splitlines()

        start = lines.index("subagents 7")
        end = lines.index("  2 more") + 1
        assert lines[start:end] == [
            "subagents 7",
            "  test/qwen count 1 read 1,006 written 5",
            "  test/opus count 6 read 246 written 30",
            "largest subagents by tokens read",
            "  ses_sub7 test/qwen read 1,006 written 5 Sub 7",
            "  ses_sub6 test/opus read 66 written 5 Sub 6",
            "  ses_sub5 test/opus read 56 written 5 Sub 5",
            "  ses_sub4 test/opus read 46 written 5 Sub 4",
            "  ses_sub3 test/opus read 36 written 5 Sub 3",
            "  2 more",
        ]

    def test_repeats_count_only_identical_commands(
        self, tmp_path: Path
    ) -> None:
        """Count a command as repeated only when its full text matches.

        The review proposes scripts for commands an agent ran again and
        again, so near matches with other arguments must not inflate
        the count.
        """
        make_transcript(
            tmp_path,
            [
                make_reply(
                    1, make_call("git status"), make_call("git status")
                ),
                make_reply(
                    1, make_call("git status --short"), make_call("ls")
                ),
            ],
        )

        lines = run_stats(tmp_path).stdout.splitlines()

        assert find_line(lines, "repeated commands") == "repeated commands 1"
        assert "  2x git status" in lines

    def test_carry_by_tool_counts_later_steps(self, tmp_path: Path) -> None:
        """Sum each tool's carry from later steps that logged tokens.

        Carry is what a review ranks outputs by, so it must count only
        steps that re-read the output. A compaction drops the output.
        A step logged with zero tokens does not count, but the step
        after it does. Each 4 characters of output is one token here.
        """
        make_transcript(
            tmp_path,
            [
                make_reply(1, make_call(output="x" * 400)),
                make_reply(0),
                make_reply(1, make_call(name="read", output="x" * 1200)),
                make_reply(1, make_call(output="x" * 40)),
                {"kind": "compaction", "at_ms": 0, "reason": "auto"},
                make_reply(1),
            ],
        )

        lines = run_stats(tmp_path).stdout.splitlines()

        start = lines.index("carry by tool")
        assert lines[start : start + 3] == [
            "carry by tool",
            "  read calls 1 tokens 300 carry 300",
            "  shell calls 2 tokens 110 carry 200",
        ]

    def test_largest_carried_outputs_capped_and_labeled(
        self, tmp_path: Path
    ) -> None:
        """List the five calls with the most carry, each with its label.

        The review proposes cutting the outputs that cost the most, so
        it needs to know which command or file made each one. A long
        list would cost the tokens the script exists to save, so only
        five are shown, and a script command shows its first line.
        """
        make_transcript(
            tmp_path,
            [
                make_reply(1, make_call("pytest\n-q", output="x" * 400)),
                make_reply(1, make_call(name="read", path="/plan.md")),
                *(make_reply(1, make_call(f"ls {n}")) for n in range(3, 7)),
                make_reply(1),
            ],
        )

        lines = run_stats(tmp_path).stdout.splitlines()

        start = lines.index("largest carried outputs")
        assert lines[start:] == [
            "largest carried outputs",
            "  carry 636 tokens 106 later steps 6 seq 1 shell pytest",
            "  carry 25 tokens 5 later steps 5 seq 2 read /plan.md",
            "  carry 16 tokens 4 later steps 4 seq 3 shell ls 3",
            "  carry 12 tokens 4 later steps 3 seq 4 shell ls 4",
            "  carry 8 tokens 4 later steps 2 seq 5 shell ls 5",
        ]


class TestContextLine:
    """The one line ``--context`` prints, which agents hand off from."""

    def test_context_reports_hub_count_share(self, tmp_path: Path) -> None:
        """Show the program's own context count as a share of the window.

        Agents hand off to a new session when this line passes the
        level. ``hub`` counts the context the way each program sends
        it, so the script must not count it again from the steps. The
        claude-code provider's IDs carry a suffix, such as
        ``opus[1m]``, which must still find the window.
        """
        make_transcript(
            tmp_path,
            [make_reply(150_000, model="opus[1m]")],
            context=120_000,
        )
        make_models(tmp_path)

        result = run_stats(tmp_path, "--context")

        assert result.stdout == "120k of 1M (12%)\n"

    def test_context_names_missing_list_and_level(
        self, tmp_path: Path
    ) -> None:
        """Name the missing model list, and still print the level.

        The list is a cache OpenCode downloads, so a new machine or a
        machine without OpenCode can lack it. The handoff level needs
        only the token count, so the command must not fail there, and
        the line says why the window is unknown.
        """
        make_transcript(tmp_path, [make_reply(250_000)], context=250_000)

        result = run_stats(tmp_path, "--context")

        models = tmp_path / ".cache/opencode/models.json"
        assert result.stdout == (
            f"250k, window unknown, no model list at {models},"
            " above the 150k handoff level\n"
        )


def test_before_compaction_lists_only_lost_messages(tmp_path: Path) -> None:
    """Print each user message from before the last compaction, cut short.

    ``conclude-session`` reads these for corrections the agent lost at
    a compaction. A message after it is still in context, and a whole
    long message costs the tokens the cut saves.
    """
    make_transcript(
        tmp_path,
        [
            {"kind": "user", "at_ms": 0, "text": "use the old\nname"},
            {"kind": "compaction", "at_ms": 0, "reason": "auto"},
            {"kind": "user", "at_ms": 0, "text": "x" * 300},
            {"kind": "compaction", "at_ms": 0, "reason": "auto"},
            {"kind": "user", "at_ms": 0, "text": "still in context"},
        ],
    )

    result = run_stats(tmp_path, "--before-compaction")

    assert result.stdout.splitlines() == [
        "1 use the old name",
        "3 " + "x" * 200,
    ]
