"""Behavior tests for the sentence checker of the plain-direct-english skill.

Each test runs check_sentences.py on a draft, as an agent does before
it sends a message or opens a pull request.
"""

import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "ai/skills/plain-direct-english/scripts/check_sentences.py"


def check(args: list[str], draft: str = "") -> subprocess.CompletedProcess:
    """Run the checker with args, giving it draft on stdin.

    Args:
        args: The command-line arguments after the script.
        draft: The text on stdin.

    Returns:
        The finished script.
    """
    return subprocess.run(
        [sys.executable, str(SCRIPT), *args],
        input=draft,
        capture_output=True,
        text=True,
    )


class TestCheckSentences:
    """The checker reports AI filler in prose and nothing else."""

    def test_reports_each_rule_by_line(self) -> None:
        """Each filler word, banned word, hedge, offer and emoji is reported.

        The agent fixes the draft from these lines alone, so a missed
        rule or a wrong line number lets the user read the filler they
        asked never to see again.
        """
        draft = (
            "A robust fix that leverages the cache.\n"
            "It reads the canonical config.\n"
            "This should probably work, I think.\n"
            "Let me know if you want changes!\n"
            "Merged \u2705\n"
            "We ensure the build works.\n"
            "Shipped \U0001f680\n"
        )

        result = check([], draft)

        assert result.returncode == 1
        assert result.stdout == (
            'line 1: filler word "robust"\n'
            'line 1: filler word "leverages"\n'
            'line 2: banned word "canonical"\n'
            'line 3: hedge "probably"\n'
            'line 3: hedge "I think"\n'
            'line 4: closing offer or praise "Let me know"\n'
            "line 5: emoji\n"
            'line 6: filler word "ensure"\n'
            "line 7: emoji\n"
        )

    def test_skips_code_and_word_parts(self) -> None:
        """Words in code blocks, in backticks or inside longer words pass.

        A command or a name may need one of these words, and
        "contractor" is not a banned word. False findings teach
        agents to ignore the checker.
        """
        draft = (
            "The contractor ran `make robust` once.\n"
            "```\n"
            "tool ensure --maybe\n"
            "```\n"
        )

        result = check([], draft)

        assert result.returncode == 0
        assert result.stdout == ""

    def test_reports_signposting_phrases(self) -> None:
        """Each empty signposting phrase is reported, even before a comma.

        These phrases announce a point instead of making it. A missed
        phrase reaches the user, who asked never to see such filler.
        """
        draft = (
            "Here is a breakdown of the fix.\n"
            "Below are the key changes.\n"
            "Crucially, the cache skips stale keys.\n"
            "Notably, retries stop after 401.\n"
            "Importantly, old files stay untouched.\n"
            "The core tension is speed versus memory.\n"
            "Here's a breakdown of the tests.\n"
        )

        result = check([], draft)

        assert result.returncode == 1
        assert result.stdout == (
            'line 1: signposting "Here is a breakdown"\n'
            'line 2: signposting "Below are the key"\n'
            'line 3: signposting "Crucially"\n'
            'line 4: signposting "Notably"\n'
            'line 5: signposting "Importantly"\n'
            'line 6: signposting "The core tension"\n'
            'line 7: signposting "Here\'s a breakdown"\n'
        )

    @pytest.mark.parametrize(
        ("draft", "expected"),
        [
            pytest.param(
                "````markdown\n```bash\necho robust\n```\nensure\n````\n"
                "Then leverage it.\n",
                'line 7: filler word "leverage"\n',
                id="backtick-fence-holds-shorter-fence",
            ),
            pytest.param(
                "~~~markdown\n```text\nrobust\n```\nensure\n~~~\n"
                "Then leverage it.\n",
                'line 7: filler word "leverage"\n',
                id="tilde-fence-holds-backtick-fence",
            ),
            pytest.param(
                "````markdown\n````text\nrobust\n`````\nThen leverage it.\n",
                'line 5: filler word "leverage"\n',
                id="longer-run-closes-fence",
            ),
            pytest.param(
                "```robust``` starts this line.\nThen leverage it.\n",
                'line 2: filler word "leverage"\n',
                id="one-line-triple-backticks-open-no-fence",
            ),
        ],
    )
    def test_fenced_code_hides_only_its_lines(
        self, draft: str, expected: str
    ) -> None:
        """A fenced block passes, and the prose after it is checked.

        Docs wrap Markdown examples in longer or tilde fences. A fence
        that closes early reports the example's words as filler, and
        one that never closes hides real filler in the rest of the
        draft.
        """
        result = check([], draft)

        assert result.returncode == 1
        assert result.stdout == expected

    def test_skips_urls_but_checks_same_line(self) -> None:
        """A URL passes, and the prose beside it is checked.

        Links often hold filler words in their paths. A false finding
        there teaches agents to ignore the checker, and a skip that
        runs past the link, such as into the next table cell, hides
        real filler.
        """
        draft = (
            "See https://example.com/robust-canonical-guide to leverage it.\n"
            "|[guide](https://example.com/a)|robust|\n"
        )

        result = check([], draft)

        assert result.returncode == 1
        assert result.stdout == (
            'line 1: filler word "leverage"\nline 2: filler word "robust"\n'
        )

    @pytest.mark.parametrize(
        "draft",
        [
            pytest.param(
                "Use ``ensure ` b`` here, not robust.\n",
                id="double-backticks-hold-lone-backtick",
            ),
            pytest.param(
                "An unclosed ` tick, then robust.\n",
                id="unclosed-backtick-stays-text",
            ),
            pytest.param(
                "Splitting ro`x`bust is not robust.\n",
                id="removed-span-keeps-words-apart",
            ),
        ],
    )
    def test_inline_code_hides_only_its_words(self, draft: str) -> None:
        """An inline code span passes, and the prose around it is checked.

        Markdown puts code that holds a lone backtick in double
        backticks. Splitting such a span, or joining the words on each
        side of one, makes a false finding. A lone backtick that hides
        the rest of its line hides real filler.
        """
        result = check([], draft)

        assert result.returncode == 1
        assert result.stdout == 'line 1: filler word "robust"\n'

    def test_missing_file_exits_two(self, tmp_path: Path) -> None:
        """A file that cannot be read exits 2 and names the file.

        Exit 0 would make a mistyped path look like a clean draft,
        and exit 1 like a draft with problems.
        """
        result = check([str(tmp_path / "gone.md")])

        assert result.returncode == 2
        assert "gone.md" in result.stderr
