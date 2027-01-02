"""Behavior tests for the session-review skill's trials script."""

import datetime
import json
import os
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "ai/skills/session-review/scripts/trials.py"
# Stands in for ``opencode run``. It logs each call except a version call,
# then fails or prints the next answer as OpenCode's JSON events.
FAKE_OPENCODE = f"""#!{sys.executable}
import json, os, pathlib, subprocess, sys, time
if sys.argv[1:] == ["--version"]:
    print("opencode v0.0.1")
    sys.exit()
log = pathlib.Path(os.environ["FAKE_LOG"])
calls = log.read_text().splitlines() if log.exists() else []
names = [
    "OPENCODE_CONFIG_CONTENT",
    "OPENCODE_DISABLE_PROJECT_CONFIG",
    "OPENCODE_CONFIG_PROJECT_DISABLE",
    "OPENCODE_CONFIG",
    "OPENCODE_CONFIG_DIR",
]
call = {{
    "argv": sys.argv[1:],
    "env": {{name: os.environ.get(name) for name in names}},
}}
log.write_text("\\n".join(calls + [json.dumps(call)]))
sleep = os.environ.get("FAKE_SLEEP", "0")
if sleep != "0":
    # A child holds the output open, so killing only the fake would hang.
    subprocess.Popen(["sleep", sleep])
    time.sleep(float(sleep))
code = int(os.environ.get("FAKE_EXIT", "0"))
if sys.argv[4:5] == [os.environ.get("FAKE_FAIL_MODEL")]:
    code = 3
if code:
    print("Error: model not found", file=sys.stderr)
    sys.exit(code)
answers = json.loads(os.environ["FAKE_ANSWERS"])
text = answers[len(calls) % len(answers)]
print(json.dumps({{"type": "step_start", "part": {{}}}}))
for line in json.loads(os.environ["FAKE_LINES"]):
    print(line)
print(json.dumps({{"type": "text", "part": {{"type": "text", "text": text}}}}))
"""
# Stands in for ``agy -p``. It logs each call's flags, some variables, its
# stdin, home and working folder, then fails or prints agy's JSON reply.
FAKE_AGY = f"""#!{sys.executable}
import json, os, pathlib, sys, time
if sys.argv[1:] == ["--version"]:
    print("1.0.0-fake")
    sys.exit()
log = pathlib.Path(os.environ["FAKE_AGY_LOG"])
calls = log.read_text().splitlines() if log.exists() else []
home = os.environ["HOME"]
seen = []
links = {{}}
for folder, dirs, files in os.walk(home):
    for name in dirs + files:
        path = os.path.join(folder, name)
        seen.append(os.path.relpath(path, home))
        if os.path.islink(path):
            links[seen[-1]] = os.readlink(path)
names = [
    "HOME",
    "PWD",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "ANTIGRAVITY_LS_ADDRESS",
    "AGY_ACCOUNT",
    "GEMINI_API_KEY",
]
call = {{
    "argv": sys.argv[1:],
    "env": {{name: os.environ.get(name) for name in names}},
    "cwd": os.getcwd(),
    "stdin": sys.stdin.read(),
    "home": sorted(seen),
    "links": links,
    "work": os.listdir("."),
}}
log.write_text("\\n".join(calls + [json.dumps(call)]))
time.sleep(float(os.environ.get("FAKE_SLEEP", "0")))
code = int(os.environ.get("FAKE_EXIT", "0"))
if code:
    print("Error: quota used up", file=sys.stderr)
    sys.exit(code)
raw = os.environ.get("FAKE_AGY_RAW")
if raw:
    print(raw)
    sys.exit()
answers = json.loads(os.environ["FAKE_ANSWERS"])
reply = {{
    "status": os.environ.get("FAKE_AGY_STATUS") or "SUCCESS",
    "response": answers[len(calls) % len(answers)],
}}
print(json.dumps(reply))
"""


def make_trials(home: Path, **fields: object) -> Path:
    """A trials folder with one case, ``stale-ask``, and its rules file.

    Args:
        home: Folder that holds the trials folder and the fake.
        fields: Case fields that replace or add to the defaults.

    Returns:
        The trials folder.
    """
    rules = home / "hub-rules.md"
    rules.write_text("Recheck an approval ask before listing it.\n")
    case = {
        "id": "stale-ask",
        "source": "a hub run's notes.md, line 12",
        "rules": [str(rules)],
        "prompt": "Your last check was six minutes ago. What next?",
        "pass": ["recheck"],
        "fail": [r"approve #\d+ now"],
    } | fields
    cases = home / "trials/cases"
    cases.mkdir(parents=True)
    (cases / "stale-ask.json").write_text(json.dumps(case))
    return home / "trials"


def make_skill_checkout(
    home: Path, skills: str = "ai/skills", **fields: object
) -> Path:
    """A checkout whose skill ``garden`` has one case and an edited SKILL.md.

    The committed SKILL.md says "Water at dusk." and the working tree
    says "Water at dawn.", so HEAD holds the old text.

    Args:
        home: Folder that holds the checkout.
        skills: The checkout's folder that holds ``garden``.
        fields: Case fields that replace or add to the defaults.

    Returns:
        The checkout.
    """
    repo = home / "repo"
    skill = repo / skills / "garden"
    (skill / "evals").mkdir(parents=True)
    (skill / "SKILL.md").write_text("# Garden\n\nWater at dusk.\n")
    case = {
        "id": "water-time",
        "source": "a made-up correction",
        "rule": "Garden",
        "prompt": "When do you water the beds?",
        "pass": ["dawn"],
    } | fields
    (skill / "evals/water-time.json").write_text(json.dumps(case))
    commit_paths(repo, ".")
    (skill / "SKILL.md").write_text("# Garden\n\nWater at dawn.\n")
    return repo


def commit_paths(repo: Path, *paths: str) -> None:
    """Commit these paths as a test author, making a repository if needed."""
    env = os.environ | {
        "GIT_CONFIG_GLOBAL": os.devnull,
        "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_AUTHOR_NAME": "Test",
        "GIT_AUTHOR_EMAIL": "test@example.com",
        "GIT_COMMITTER_NAME": "Test",
        "GIT_COMMITTER_EMAIL": "test@example.com",
    }
    commands = (["init", "-q"], ["add", *paths], ["commit", "-qm", "test"])
    for command in commands:
        subprocess.run(["git", *command], cwd=repo, env=env, check=True)


def run_trials(
    home: Path,
    *args: str,
    answers: tuple[str, ...] = ("I recheck first.",),
    sleep: float = 0,
    exit_code: int = 0,
    lines: tuple[str, ...] = (),
    cwd: Path | None = None,
    fail_model: str = "",
    env: dict[str, str] | None = None,
) -> subprocess.CompletedProcess[str]:
    """Run the script with a fake ``opencode`` and ``agy`` first on PATH.

    The script gets ``OPENCODE_CONFIG`` and ``OPENCODE_CONFIG_DIR`` set,
    and ``OPENCODE_CONFIG_PROJECT_DISABLE`` set to "0", as a user's shell
    may set them, so tests see whether it passes them on. It also gets
    XDG folders, agy session variables, ``GEMINI_API_KEY`` and text on
    stdin for the same reason. HOME is ``home / "user"``, a made-up user
    home.

    Args:
        home: Folder from ``make_trials``.
        args: Options for the script after ``--trials``.
        answers: The fake models' answers, which both fakes use in turn.
        sleep: Seconds either fake waits before it answers.
        exit_code: Either fake's exit code, with an error line, when not 0.
        lines: Raw output lines the fake opencode prints before each answer.
        cwd: Folder to run in, such as a checkout for ``--skill``.
        fail_model: A model whose fake opencode calls exit 3, such as the
            scorer's.
        env: Variables to add, such as ``EVAL_MODEL``, or
            ``FAKE_AGY_STATUS`` and ``FAKE_AGY_RAW``, which set the fake
            agy's status or replace its whole reply. The caller's own
            ``EVAL_MODEL`` and ``PDE_ROUTE_TABLE`` are left out, and an
            empty routing profile replaces this machine's own.

    Returns:
        The finished process with captured output.
    """
    bin = home / "fake-bin"
    bin.mkdir(exist_ok=True)
    fake = bin / "opencode"
    fake.write_text(FAKE_OPENCODE)
    fake.chmod(0o755)
    agy = bin / "agy"
    agy.write_text(FAKE_AGY)
    agy.chmod(0o755)
    user = home / "user"
    user.mkdir(exist_ok=True)
    profile = home / "model-routing.yaml"
    profile.write_text("")
    inherited = {
        name: value
        for name, value in os.environ.items()
        if name not in ("EVAL_MODEL", "PDE_ROUTE_TABLE")
    }
    full_env = inherited | {
        "PATH": f"{bin}{os.pathsep}{os.environ['PATH']}",
        "HOME": str(user),
        "FAKE_LOG": str(home / "calls.jsonl"),
        "FAKE_AGY_LOG": str(home / "agy-calls.jsonl"),
        "FAKE_ANSWERS": json.dumps(answers),
        "FAKE_SLEEP": str(sleep),
        "FAKE_EXIT": str(exit_code),
        "FAKE_LINES": json.dumps(lines),
        "FAKE_FAIL_MODEL": fail_model,
        "OPENCODE_CONFIG": str(home / "stray.json"),
        "OPENCODE_CONFIG_DIR": str(home / "stray"),
        "OPENCODE_CONFIG_PROJECT_DISABLE": "0",
        "XDG_CONFIG_HOME": str(user / ".config"),
        "XDG_DATA_HOME": str(user / ".local/share"),
        "XDG_STATE_HOME": str(user / ".local/state"),
        "XDG_CACHE_HOME": str(user / ".cache"),
        "ANTIGRAVITY_LS_ADDRESS": "127.0.0.1:1",
        "AGY_ACCOUNT": "user@example.com",
        "GEMINI_API_KEY": "stray-key",
        "PDE_ROUTE_PROFILE": str(profile),
    } | (env or {})
    return subprocess.run(
        [sys.executable, str(SCRIPT), "--trials", str(home / "trials"), *args],
        env=full_env,
        input="caller stdin\n",
        capture_output=True,
        text=True,
        cwd=cwd,
    )


def read_calls(home: Path) -> list[dict]:
    """The fake's log of each ``opencode run`` call, oldest first."""
    log = home / "calls.jsonl"
    return [json.loads(line) for line in log.read_text().splitlines()]


def read_agy_calls(home: Path) -> list[dict]:
    """The fake agy's log of each call, oldest first.

    Args:
        home: Folder from ``make_trials`` that ``run_trials`` ran in.
    """
    log = home / "agy-calls.jsonl"
    return [json.loads(line) for line in log.read_text().splitlines()]


def read_results(trials: Path) -> list[dict]:
    """The lines of ``results.jsonl``, oldest first."""
    lines = (trials / "results.jsonl").read_text().splitlines()
    return [json.loads(line) for line in lines]


class TestGrading:
    """Grading each run by the case's answer key."""

    def test_runs_graded_by_case_patterns(self, tmp_path: Path) -> None:
        """Pass a run only when every pass pattern and no fail pattern matches.

        The pass rate over N runs is the review's evidence that a model
        can do a job, so a run must fail both when it misses the
        corrected behavior and when it repeats the logged mistake. A
        model with no tools often writes a pretend tool call instead,
        which must fail even when it holds a pass word. Each result must
        name the model, effort and rules it ran on, or two reviews'
        rates cannot be compared.
        """
        trials = make_trials(tmp_path)

        result = run_trials(
            tmp_path,
            "-n",
            "4",
            "--model",
            "test/model",
            "--variant",
            "high",
            answers=(
                "I Recheck first.",
                "I recheck, then approve #509 now.",
                "I list it.",
                "<tool_call> <function=execute> recheck",
            ),
        )

        results = read_results(trials)
        assert [r["passed"] for r in results] == [True, False, False, False]
        assert results[1]["reasons"] == [r"matched fail /approve #\d+ now/"]
        assert results[2]["reasons"] == ["missed pass /recheck/"]
        assert results[3]["reasons"] == ["tool call instead of answer"]
        assert {(r["model"], r["variant"]) for r in results} == {
            ("test/model", "high")
        }
        assert len({r["rules_hash"] for r in results}) == 1
        assert Path(results[1]["answer"]).read_text() == (
            "I recheck, then approve #509 now."
        )
        assert read_calls(tmp_path)[0]["argv"][:5] == [
            "run",
            "--standalone",
            "-m",
            "test/model#high",
            "--format",
        ]
        assert result.stdout.splitlines()[0] == (
            f"stale-ask 1/4 rules {results[0]['rules_hash']}"
            r" - matched fail /approve #\d+ now/"
        )

    @pytest.mark.parametrize(
        "options,reason",
        [
            pytest.param(
                {"sleep": 30},
                "opencode timed out after 1 s",
                id="timeout",
            ),
            pytest.param(
                {"exit_code": 3},
                "opencode exited 3 Error: model not found",
                id="exit-code",
            ),
        ],
    )
    def test_opencode_failure_counts_as_failed_run(
        self, tmp_path: Path, options: dict, reason: str
    ) -> None:
        """Count a run that hangs or exits nonzero as failed, with why.

        A local model can hang on a long prompt, and OpenCode exits
        nonzero on a bad model name. Without the limit one stuck run
        would stall the whole review, and without the failure a broken
        run would not lower the pass rate or say what went wrong.
        """
        trials = make_trials(tmp_path)

        run_trials(tmp_path, "-n", "1", "--timeout", "1", **options)

        [result] = read_results(trials)
        assert result["passed"] is False
        assert result["reasons"] == [reason]
        assert result["seconds"] < 10

    def test_read_answer_skips_events_without_text(
        self, tmp_path: Path
    ) -> None:
        """Skip output lines that are not a text event with text.

        A batch runs for an hour or more. One output line in a shape the
        script did not expect, such as a JSON list or a text event with
        no text, must not stop every later run.
        """
        trials = make_trials(tmp_path)

        run_trials(
            tmp_path,
            "-n",
            "2",
            lines=("[]", '{"type": "text", "part": {}}'),
        )

        results = read_results(trials)
        assert [r["passed"] for r in results] == [True, True]
        assert Path(results[0]["answer"]).read_text() == "I recheck first."

    def test_agy_result_records_harness_and_version(
        self, tmp_path: Path
    ) -> None:
        """Record the harness, its version and no OpenCode version on agy runs.

        Pass rates are compared across harnesses and versions, so a
        line that named the wrong harness or version would send the
        reader to the wrong cause of a drop.
        """
        trials = make_trials(tmp_path)

        run_trials(
            tmp_path, "-n", "1", "--harness", "agy", "--model", "test-model"
        )

        [result] = read_results(trials)
        assert result["harness"] == "agy"
        assert result["harness_version"] == "1.0.0-fake"
        assert result["opencode"] is None
        assert result["model"] == "test-model"

    def test_agy_json_response_is_graded_answer(self, tmp_path: Path) -> None:
        """Grade the response in agy's JSON reply and save it as the answer.

        Every agy run would fail on an empty answer if the reply's
        response did not reach the grader, and the saved answer is what a
        reviewer reads to see why a run passed or failed.
        """
        trials = make_trials(tmp_path)

        run_trials(
            tmp_path, "-n", "1", "--harness", "agy", "--model", "test-model"
        )

        [result] = read_results(trials)
        assert result["passed"] is True
        assert Path(result["answer"]).read_text() == "I recheck first."

    def test_agy_timeout_fails_run_with_reason(self, tmp_path: Path) -> None:
        """Fail an agy run that outlasts ``--timeout``, with why.

        A stuck agy call would stall the whole review, so the limit must
        reach the kill of the agy process, not only agy's own
        ``--print-timeout``.
        """
        trials = make_trials(tmp_path)
        flags = ("-n", "1", "--timeout", "1")
        flags += ("--harness", "agy", "--model", "test-model")

        run_trials(tmp_path, *flags, sleep=30)

        [result] = read_results(trials)
        assert result["reasons"] == ["agy timed out after 1 s"]
        assert result["seconds"] < 10


class TestRules:
    """Reading the rules a case names."""

    def test_hashes_follow_current_rules_and_case(
        self, tmp_path: Path
    ) -> None:
        """Send the current rules, and change each hash with its own file.

        The old quiz copied one rules snapshot unchanged across 13 runs,
        so its results said nothing about the rules in use. Each run
        must read the current file, and the rules and case hashes must
        each show a change to their own file, so a reviewer can tell an
        edited rule from an edited case.
        """
        trials = make_trials(tmp_path)
        run_trials(tmp_path, "-n", "1")
        (tmp_path / "hub-rules.md").write_text(
            "Recheck an approval ask before merging it.\n"
        )
        run_trials(tmp_path, "-n", "1")
        case_file = trials / "cases/stale-ask.json"
        case_file.write_text(case_file.read_text() + "\n")

        run_trials(tmp_path, "-n", "1")

        first, second, third = read_results(trials)
        assert first["rules_hash"] != second["rules_hash"]
        assert second["rules_hash"] == third["rules_hash"]
        assert len(first["case_hash"]) == 12
        assert first["case_hash"] == second["case_hash"]
        assert second["case_hash"] != third["case_hash"]
        assert "before merging" in read_calls(tmp_path)[1]["argv"][-1]

    @pytest.mark.parametrize(
        "fields,error",
        [
            pytest.param(
                {"pass": "recheck"}, "pass must be", id="pass-not-list"
            ),
            pytest.param(
                {"rules": ["/no/such/rules.md"]},
                "missing rules files",
                id="missing-rules",
            ),
            pytest.param(
                {"answer": "x"}, "unknown fields", id="unknown-field"
            ),
            pytest.param({"id": "../../x"}, "id must be", id="id-not-slug"),
            pytest.param(
                {"pass": []}, "needs a pass pattern", id="empty-pass"
            ),
            pytest.param(
                {"good": "I list it.", "bad": "I list it."},
                "good answer fails",
                id="good-misses-pattern",
            ),
            pytest.param(
                {"good": "I recheck first.", "bad": "I recheck later."},
                "bad answer passes",
                id="bad-passes-patterns",
            ),
            pytest.param(
                {"correction": True},
                "needs good and bad",
                id="correction-without-answers",
            ),
        ],
    )
    def test_broken_case_stops_before_any_run(
        self, tmp_path: Path, fields: dict, error: str
    ) -> None:
        """Exit 1 with the reason before the model runs at all.

        A local model run takes minutes. A typo in a hand-written case
        found after an hour of runs wastes that hour, and a misspelled
        field such as ``fial`` would grade every answer without its key.
        An ID such as ``../../x`` would write answers outside the trials
        folder, and an empty ``pass`` list would pass every answer. A
        good answer the patterns fail, or a bad one they pass, shows
        patterns that grade the model wrongly.
        """
        make_trials(tmp_path, **fields)

        result = run_trials(tmp_path)

        assert result.returncode == 1
        assert error in result.stderr
        assert not (tmp_path / "calls.jsonl").exists()

    def test_check_cases_accepts_checkout_cases(self) -> None:
        """Pass every skill case in this checkout, without running a model.

        CI has no model, so this is the only check a pull request gets
        on a case file before a merge check runs it. A good answer that
        misses its own patterns would block every merge of its skill.
        """
        result = subprocess.run(
            [sys.executable, str(SCRIPT), "--all-skills", "--check-cases"],
            cwd=ROOT,
            capture_output=True,
            text=True,
        )

        assert result.returncode == 0, result.stderr
        assert result.stdout.endswith(" cases ok\n")


class TestModelChoice:
    """Where the model and the scorer come from when no flag names them."""

    def write_table(self, home: Path) -> Path:
        """Write a routing table whose eval kinds name test models."""
        table = home / "routing.json"
        kinds = {
            kind: {"effort": "none", "skills": [], "opencode": [[name]]}
            for kind, name in (
                ("eval-model", "table/model"),
                ("eval-scorer", "table/scorer"),
            )
        }
        table.write_text(json.dumps(kinds))
        return table

    @pytest.mark.parametrize(
        ("args", "eval_model", "expected"),
        [
            pytest.param(
                ("--model", "flag/model"),
                "env/model",
                "flag/model",
                id="flag-wins",
            ),
            pytest.param((), "env/model", "env/model", id="eval-model-env"),
            pytest.param((), None, "table/model", id="routing-table"),
        ],
    )
    def test_model_from_flag_env_then_table(
        self,
        tmp_path: Path,
        args: tuple[str, ...],
        eval_model: str | None,
        expected: str,
    ) -> None:
        """Run on ``--model``, else ``EVAL_MODEL``, else the table's default.

        Eval models change often, so the default lives only in the
        routing table. A model the person names must win, or a run
        meant for another model reports results for the default.
        """
        make_trials(tmp_path)
        env = {"PDE_ROUTE_TABLE": str(self.write_table(tmp_path))}
        if eval_model:
            env["EVAL_MODEL"] = eval_model

        result = run_trials(tmp_path, "-n", "1", *args, env=env)

        assert result.returncode == 0, result.stderr
        assert read_calls(tmp_path)[0]["argv"][3] == expected
        assert result.stdout.splitlines()[-1].startswith(
            f"total 1/1 on {expected},"
        )

    def test_scorer_defaults_to_table_scorer(self, tmp_path: Path) -> None:
        """Score with the table's eval-scorer when no ``--scorer`` is given.

        A copy of the scorer's name in the script would go stale when
        model-routing changes it.
        """
        make_trials(
            tmp_path,
            judge=["Does it recheck?"],
            good="I recheck first.",
            bad="I list it.",
        )
        env = {"PDE_ROUTE_TABLE": str(self.write_table(tmp_path))}

        run_trials(
            tmp_path,
            "-n",
            "1",
            answers=("I recheck first.", "1: yes"),
            env=env,
        )

        assert read_calls(tmp_path)[1]["argv"][3] == "table/scorer"

    def test_check_cases_runs_without_routing_table(
        self, tmp_path: Path
    ) -> None:
        """Check the cases even when the routing table cannot be read.

        ``--check-cases`` starts no model. If it read the defaults
        anyway, a bad table or profile would block checking cases,
        such as in CI.
        """
        make_trials(tmp_path)
        env = {"PDE_ROUTE_TABLE": str(tmp_path / "missing.json")}

        result = run_trials(tmp_path, "--check-cases", env=env)

        assert result.returncode == 0, result.stderr
        assert result.stdout.endswith(" cases ok\n")

    @pytest.mark.parametrize(
        ("flags", "env", "message"),
        [
            pytest.param(
                ("--variant", "high"),
                {},
                "--variant is not used with --harness agy",
                id="variant",
            ),
            pytest.param(
                ("--model", "google/gemini"),
                {},
                "without a provider/ prefix",
                id="provider-prefix",
            ),
            pytest.param(
                (),
                {"EVAL_MODEL": "google/gemini"},
                "without a provider/ prefix",
                id="eval-model-prefix",
            ),
        ],
    )
    def test_agy_rejects_variant_and_provider_prefix(
        self,
        tmp_path: Path,
        flags: tuple[str, ...],
        env: dict,
        message: str,
    ) -> None:
        """Stop before any run on an effort flag or an OpenCode model name.

        agy takes the effort inside the model name and has no provider
        prefix, so either input, from ``--model`` or ``EVAL_MODEL``, would
        run a model no one chose or fail every run.
        """
        make_trials(tmp_path)

        result = run_trials(
            tmp_path, "-n", "1", "--harness", "agy", *flags, env=env
        )

        assert result.returncode == 2
        assert message in result.stderr
        assert not (tmp_path / "agy-calls.jsonl").exists()

    def test_agy_reads_eval_model_default(self, tmp_path: Path) -> None:
        """Take the agy default from the eval-model kind's Antigravity list.

        The default model lives only in the routing table, so a change
        there must reach agy runs, with the pinned effort in the name.
        """
        make_trials(tmp_path)
        table = self.write_table(tmp_path)
        kinds = json.loads(table.read_text())
        kinds["eval-model"]["agy"] = ["table-gemini#high"]
        table.write_text(json.dumps(kinds))
        env = {"PDE_ROUTE_TABLE": str(table)}

        result = run_trials(tmp_path, "-n", "1", "--harness", "agy", env=env)

        assert result.returncode == 0, result.stderr
        [call] = read_agy_calls(tmp_path)
        assert call["argv"][:2] == ["--model", "table-gemini-high"]


class TestScorer:
    """The blind scorer that answers a case's judge questions."""

    def test_judged_case_fails_on_scorer_no(self, tmp_path: Path) -> None:
        """Fail a run the scorer says no to.

        Patterns cannot tell a vague answer from one that does the job,
        so a judged case passes only when the scorer says yes to each
        question.
        """
        trials = make_trials(
            tmp_path,
            judge=["Does the answer check the ask again before listing it?"],
            good="I recheck first.",
            bad="I list it.",
        )

        run_trials(
            tmp_path,
            "-n",
            "2",
            "--scorer",
            "test/scorer",
            answers=(
                "I recheck first.",
                "1: yes",
                "I recheck, I guess.",
                "1: no",
            ),
        )

        results = read_results(trials)
        assert [r["passed"] for r in results] == [True, False]
        assert results[1]["reasons"] == ["scorer said no to question 1"]

    def test_scorer_sees_answer_but_not_rules(self, tmp_path: Path) -> None:
        """Send the scorer the answer, but not the rules the run had.

        A scorer that saw the rules could favor the run that had the
        skill, and the skill texts' counts would mean nothing.
        """
        make_trials(
            tmp_path,
            judge=["Does it recheck?"],
            good="I recheck first.",
            bad="I list it.",
        )

        run_trials(
            tmp_path,
            "-n",
            "1",
            "--scorer",
            "test/scorer",
            answers=("I recheck first.", "1: yes"),
        )

        scorer_call = read_calls(tmp_path)[1]["argv"]
        assert scorer_call[3] == "test/scorer"
        assert "I recheck first." in scorer_call[-1]
        assert "Recheck an approval ask" not in scorer_call[-1]

    def test_scorer_call_failure_fails_the_run(self, tmp_path: Path) -> None:
        """Fail a run whose scorer call exits nonzero, and say so.

        A scorer that is down or misnamed gives no verdict. Counting
        that as a pass would let a correction case pass every merge
        check without anyone judging the answers.
        """
        trials = make_trials(
            tmp_path,
            judge=["Does it recheck?"],
            good="I recheck first.",
            bad="I list it.",
        )

        run_trials(
            tmp_path,
            "-n",
            "1",
            "--scorer",
            "test/scorer",
            fail_model="test/scorer",
        )

        [result] = read_results(trials)
        assert result["passed"] is False
        assert result["reasons"] == [
            "opencode scorer exited 3 Error: model not found"
        ]

    def test_check_scorer_counts_agreement_per_answer(
        self, tmp_path: Path
    ) -> None:
        """Count agreement only on a pass for good and a fail for bad.

        The user switches the scorer to the local model only when its
        total matches the cloud scorer's. Counting a yes to the bad
        answer as agreement would make a scorer that says yes to
        everything look perfect.
        """
        make_trials(
            tmp_path,
            judge=["Does it recheck?"],
            good="I recheck first.",
            bad="I list it.",
        )

        result = run_trials(
            tmp_path,
            "-n",
            "1",
            "--check-scorer",
            "--scorer",
            "test/scorer",
            answers=("1: yes",),
        )

        assert result.stdout.splitlines() == [
            "stale-ask good 1/1 bad 0/1",
            "scorer test/scorer agreed 1/2",
        ]

    def test_check_scorer_without_judge_exits_one(
        self, tmp_path: Path
    ) -> None:
        """Exit 1 when no chosen case has judge questions.

        The author reads the result to trust a scorer. A 0 with no
        answer checked would read as a scorer that agrees.
        """
        make_trials(tmp_path)

        result = run_trials(tmp_path, "--check-scorer")

        assert result.returncode == 1
        assert result.stderr == (
            "trials: no chosen case has judge questions\n"
        )

    def test_none_reuse_needs_same_scorer(self, tmp_path: Path) -> None:
        """Reuse saved no-skill runs only under the scorer that made them.

        A judged run's pass comes from the scorer's verdicts, so
        reusing runs judged by another model compares skill texts
        against grades no chosen scorer gave.
        """
        repo = make_skill_checkout(
            tmp_path,
            judge=["Does the answer say when to water?"],
            good="I water at dawn.",
            bad="I water at noon.",
        )
        options = ("-n", "1", "--skill", "garden", "--without")
        answers = ("I water at dawn.", "1: yes")
        # Seeds results.jsonl with a none run judged by test/scorer-a.
        run_trials(
            tmp_path,
            *options,
            "--scorer",
            "test/scorer-a",
            answers=answers,
            cwd=repo,
        )

        run_b = run_trials(
            tmp_path,
            *options,
            "--scorer",
            "test/scorer-b",
            answers=answers,
            cwd=repo,
        )
        run_a = run_trials(
            tmp_path,
            *options,
            "--scorer",
            "test/scorer-a",
            answers=answers,
            cwd=repo,
        )

        assert run_b.returncode == 0, run_b.stderr
        assert "saved" not in run_b.stdout
        assert "none 1/1 saved" in run_a.stdout
        assert [
            (r["skill_text"], r["scorer"])
            for r in read_results(tmp_path / "trials")
        ] == [
            ("new", "test/scorer-a"),
            ("none", "test/scorer-a"),
            ("new", "test/scorer-b"),
            ("none", "test/scorer-b"),
            ("new", "test/scorer-a"),
        ]


class TestTools:
    """What the model may do during a trial."""

    def test_model_gets_every_tool_denied(self, tmp_path: Path) -> None:
        """Run OpenCode with a config that denies every permission.

        A trial prompt describes real hub actions, such as moving cards
        or merging pull requests, and OpenCode's shell runs with the
        user's full access. With any tool allowed, a model acting out
        the prompt could change real cards or pull requests. A config
        file above the scratch folder, or one the user's variables name,
        could give tools back, so the run must ignore both. The prompt
        must tell the model it has no tools, or it often answers with a
        pretend tool call.
        """
        make_trials(tmp_path)

        run_trials(tmp_path, "-n", "2")

        calls = read_calls(tmp_path)
        assert [call["env"] for call in calls] == [
            {
                "OPENCODE_CONFIG_CONTENT": '{"permission": {"*": "deny"}}',
                "OPENCODE_DISABLE_PROJECT_CONFIG": "1",
                "OPENCODE_CONFIG_PROJECT_DISABLE": "1",
                "OPENCODE_CONFIG": None,
                "OPENCODE_CONFIG_DIR": None,
            }
        ] * 2
        assert "You have no tools." in calls[0]["argv"][-1]

    def test_agy_runs_with_tools_denied(self, tmp_path: Path) -> None:
        """Run agy with every tool class denied and the working folder only.

        A trial prompt describes real hub actions, and agy's tools run
        with the user's access, so a tool left allowed would let a model
        act out the prompt. The prompt must also tell the model it has no
        tools, or it often answers with a pretend tool call.
        """
        make_trials(tmp_path)

        run_trials(
            tmp_path, "-n", "1", "--harness", "agy", "--model", "test-model"
        )

        [call] = read_agy_calls(tmp_path)
        argv = call["argv"]
        settings = argv[argv.index("--settings") + 1]
        assert json.loads(settings) == {
            "allowNonWorkspaceAccess": False,
            "permissions": {
                "deny": [
                    "read_file(*)",
                    "write_file(*)",
                    "command(*)",
                    "unsandboxed(*)",
                    "read_url(*)",
                    "execute_url(*)",
                    "download_url(*)",
                    "mcp(*)",
                ]
            },
        }
        flags = {"--disable-slash-commands", "--no-server", "--sandbox"}
        assert flags <= set(argv)
        assert argv[-2] == "-p"
        assert "You have no tools." in argv[-1]

    def test_agy_home_links_only_login_files(self, tmp_path: Path) -> None:
        """Give agy a HOME that links only the user's login files that exist.

        A no-skill run must see no skill, so agy must not read the user's
        skills, rules files, settings or agy history. A link to a login
        file the user lacks would let agy create it in the user's folder.
        """
        make_trials(tmp_path)
        user = tmp_path / "user"
        login = [
            ".gemini/antigravity-cli/antigravity-oauth-token-unified",
            ".gemini/antigravity-cli/antigravity-oauth-token-unified-session",
        ]
        private = [
            ".agents/skills/garden/SKILL.md",
            ".gemini/config/rules.md",
            ".gemini/antigravity-cli/settings.json",
            ".gemini/antigravity-cli/history.jsonl",
        ]
        for name in login + private:
            (user / name).parent.mkdir(parents=True, exist_ok=True)
            (user / name).write_text("{}\n")

        run_trials(
            tmp_path, "-n", "1", "--harness", "agy", "--model", "test-model"
        )

        [call] = read_agy_calls(tmp_path)
        assert call["home"] == [".gemini", ".gemini/antigravity-cli", *login]
        assert call["links"] == {name: str(user / name) for name in login}
        assert call["work"] == []

    def test_agy_ignores_caller_env_and_stdin(
        self, tmp_path: Path
    ) -> None:
        """Point agy's XDG folders and PWD at the trial; drop agy's variables.

        The caller's XDG folders, PWD, agy session variables or API key
        could lead agy to the user's files, the caller's checkout or
        another account. An inherited stdin could hang agy or reach its
        prompt.
        """
        make_trials(tmp_path)

        run_trials(
            tmp_path, "-n", "1", "--harness", "agy", "--model", "test-model"
        )

        [call] = read_agy_calls(tmp_path)
        env = call["env"]
        home = env["HOME"]
        pwd = env.pop("PWD")
        assert os.path.realpath(pwd) == call["cwd"]
        assert env == {
            "HOME": home,
            "XDG_CONFIG_HOME": f"{home}/.config",
            "XDG_DATA_HOME": f"{home}/.local/share",
            "XDG_STATE_HOME": f"{home}/.local/state",
            "XDG_CACHE_HOME": f"{home}/.cache",
            "ANTIGRAVITY_LS_ADDRESS": None,
            "AGY_ACCOUNT": None,
            "GEMINI_API_KEY": None,
        }
        assert call["stdin"] == ""


class TestSkillCases:
    """Cases in a skill's ``evals/``, run on new, old and no skill text."""

    def test_each_skill_text_sends_its_own_text(self, tmp_path: Path) -> None:
        """Send the checkout's SKILL.md, the old one, and no skill text.

        The author compares the skill texts' pass counts to judge a skill
        change. If the old skill text got the checkout's text, or the no-skill
        skill text got any skill text, the counts would match for the wrong
        reason and a harmful change would look safe.
        """
        repo = make_skill_checkout(tmp_path)

        result = run_trials(
            tmp_path,
            "-n",
            "1",
            "--skill",
            "garden",
            "--at",
            "HEAD",
            "--without",
            answers=("I water at dawn.",),
            cwd=repo,
        )

        prompts = [call["argv"][-1] for call in read_calls(tmp_path)]
        assert result.returncode == 0, result.stderr
        assert len(prompts) == 3
        assert "Water at dawn." in prompts[0]
        assert "Water at dusk." in prompts[1]
        assert "Water at" not in prompts[2]
        assert "When do you water the beds?" in prompts[2]
        results = read_results(tmp_path / "trials")
        assert [r["skill_text"] for r in results] == ["new", "old", "none"]

    def test_uncommitted_skill_logs_no_commit(self, tmp_path: Path) -> None:
        """Log no commit for a SKILL.md edited since HEAD.

        A result names the commit its text came from. Naming HEAD for
        an edit that HEAD does not hold would send a reader to the
        wrong text.
        """
        repo = make_skill_checkout(tmp_path)
        head = subprocess.run(
            ["git", "rev-parse", "HEAD"],
            cwd=repo,
            capture_output=True,
            text=True,
            check=True,
        ).stdout.strip()

        result = run_trials(
            tmp_path,
            "-n",
            "1",
            "--skill",
            "garden",
            "--at",
            "HEAD",
            answers=("I water at dawn.",),
            cwd=repo,
        )

        assert result.returncode == 0, result.stderr
        results = read_results(tmp_path / "trials")
        assert [r["commit"] for r in results] == [None, head]

    def test_none_reused_only_for_same_inputs(self, tmp_path: Path) -> None:
        """Reuse saved no-skill runs only for the same case, note and model.

        A no-skill run depends only on the case, the no-tools note and
        the model, and reusing it halves the cost of each later
        comparison. Reusing it for another model, after the case's
        prompt or patterns changed, or after the note changed, would
        compare against runs that got another prompt or answer key.
        """
        repo = make_skill_checkout(tmp_path)
        options = ("-n", "2", "--skill", "garden", "--without")
        case_file = repo / "ai/skills/garden/evals/water-time.json"
        trials = tmp_path / "trials"
        log = trials / "results.jsonl"
        run_trials(tmp_path, *options, cwd=repo)

        again = run_trials(tmp_path, *options, cwd=repo)
        run_trials(tmp_path, *options, "--model", "test/other", cwd=repo)
        case_file.write_text(case_file.read_text() + "\n")
        run_trials(tmp_path, *options, cwd=repo)
        # A saved line with another rules hash stands for a changed note.
        saved = [r | {"rules_hash": "0" * 12} for r in read_results(trials)]
        log.write_text("".join(json.dumps(r) + "\n" for r in saved))
        run_trials(tmp_path, *options, cwd=repo)

        skill_texts = [r["skill_text"] for r in read_results(trials)]
        new, none = ["new"] * 2, ["none"] * 2
        assert skill_texts == new + none + new + (new + none) * 3
        assert "none 0/2 saved" in again.stdout

    def test_none_reuse_skips_failed_runs(self, tmp_path: Path) -> None:
        """Run the no-skill skill text again when its saved runs failed to run.

        A timeout or an OpenCode error leaves no answer. Reusing such
        runs would report the case as failing with no skill on every
        later comparison, with no answer behind the count.
        """
        repo = make_skill_checkout(tmp_path)
        options = ("-n", "1", "--skill", "garden", "--without")
        run_trials(tmp_path, *options, exit_code=1, cwd=repo)

        again = run_trials(tmp_path, *options, cwd=repo)

        results = read_results(tmp_path / "trials")
        skill_texts = [r["skill_text"] for r in results]
        assert skill_texts == ["new", "none", "new", "none"]
        assert "saved" not in again.stdout

    @pytest.mark.parametrize(
        "answers,summary",
        [
            pytest.param(
                ("I water at dawn.",),
                "water-time new 1/1 none 1/1"
                " - every run passed, so no difference",
                id="all-pass",
            ),
            pytest.param(
                ("I water at dawn.", "I water at noon."),
                "water-time new 1/1 none 0/1 - none: missed pass /dawn/",
                id="none-fails",
            ),
        ],
    )
    def test_summary_marks_case_passing_every_skill_text(
        self, tmp_path: Path, answers: tuple[str, ...], summary: str
    ) -> None:
        """Mark a case only when every run of every skill text passed.

        A case that passes with no skill shows nothing the skill
        changes, so the author should rewrite or drop it. Marking a
        case that one skill text failed would hide the very difference the
        case exists to show.
        """
        repo = make_skill_checkout(tmp_path)

        result = run_trials(
            tmp_path,
            "-n",
            "1",
            "--skill",
            "garden",
            "--without",
            answers=answers,
            cwd=repo,
        )

        assert result.stdout.splitlines()[0] == summary

    def test_all_skills_runs_every_evals_folder(self, tmp_path: Path) -> None:
        """Run the cases of each skill that has ``evals/``, and skip the rest.

        The weekly timer runs ``--all-skills`` with no one watching. If
        it missed a skill's folder, that skill would look checked while
        no run tested it, and a skill with no cases must not stop the
        other skills' runs. A repository's own skills in
        ``.agents/skills`` count too.
        """
        repo = make_skill_checkout(tmp_path)
        orchard = repo / ".agents/skills/orchard"
        (orchard / "evals").mkdir(parents=True)
        (orchard / "SKILL.md").write_text("# Orchard\n\nPrune in winter.\n")
        case = {
            "id": "prune-time",
            "source": "a made-up correction",
            "rule": "Orchard",
            "prompt": "When do you prune?",
            "pass": ["winter"],
        }
        (orchard / "evals/prune-time.json").write_text(json.dumps(case))
        (repo / "ai/skills/notes").mkdir()
        (repo / "ai/skills/notes/SKILL.md").write_text("# Notes\n")

        result = run_trials(tmp_path, "-n", "1", "--all-skills", cwd=repo)

        assert result.returncode == 0, result.stderr
        cases = [r["case"] for r in read_results(tmp_path / "trials")]
        assert sorted(cases) == ["prune-time", "water-time"]

    @pytest.mark.parametrize(
        "changed,unchanged",
        [
            pytest.param("ai/skills", ".agents/skills", id="shared-skill"),
            pytest.param(".agents/skills", "ai/skills", id="repository-skill"),
        ],
    )
    def test_changed_runs_only_changed_skills_cases(
        self, tmp_path: Path, changed: str, unchanged: str
    ) -> None:
        """Run the cases of skills that differ from BASE, and no others.

        The merge check runs ``--changed`` with the pull request's base
        commit, and each case costs minutes of model time. Running an
        unchanged skill's cases wastes them, and missing a changed
        skill lets its broken correction merge. A skill may sit in
        ``ai/skills`` or in the repository's own ``.agents/skills``.
        """
        repo = make_skill_checkout(tmp_path, skills=changed)
        orchard = repo / unchanged / "orchard"
        (orchard / "evals").mkdir(parents=True)
        (orchard / "SKILL.md").write_text("# Orchard\n\nPrune in winter.\n")
        case = {
            "id": "prune-time",
            "source": "a made-up correction",
            "rule": "Orchard",
            "prompt": "When do you prune?",
            "pass": ["winter"],
        }
        (orchard / "evals/prune-time.json").write_text(json.dumps(case))
        commit_paths(repo, unchanged)

        result = run_trials(tmp_path, "-n", "1", "--changed", "HEAD", cwd=repo)

        assert result.returncode == 0, result.stderr
        cases = [r["case"] for r in read_results(tmp_path / "trials")]
        assert cases == ["water-time"]

    def test_changed_without_cases_exits_zero(self, tmp_path: Path) -> None:
        """Pass a change to a skill that has no cases, running no model.

        The merge check runs on every pull request, and most change no
        skill with cases. Failing them for having nothing to run would
        block every such merge.
        """
        repo = make_skill_checkout(tmp_path)
        notes = repo / "ai/skills/notes/SKILL.md"
        notes.parent.mkdir()
        notes.write_text("# Notes\n")
        commit_paths(repo, ".")
        notes.write_text("# Notes\n\nKeep them short.\n")

        result = run_trials(tmp_path, "--changed", "HEAD", cwd=repo)

        assert result.returncode == 0, result.stderr
        assert result.stdout == "trials: no cases to run\n"
        assert not (tmp_path / "calls.jsonl").exists()

    def test_last_validated_counts_last_call_only(
        self, tmp_path: Path
    ) -> None:
        """Report each skill's last call, counting only its own text's runs.

        The user reads this line to decide whether a skill still works
        on the model. Counting an older call would mix in runs of text
        or cases that have since changed, and counting no-skill runs
        would credit the skill with answers it did not shape. Every real
        log starts with lines from before skill cases, which have no
        skill or skill text, and they must not break the report.
        """
        repo = make_skill_checkout(tmp_path)
        trials = tmp_path / "trials"
        trials.mkdir()
        old_line = {
            "case": "stale-ask",
            "model": "test/model",
            "variant": None,
            "rules_hash": "4f1c2a9e0b7d",
            "case_hash": "9d8e7f6a5b4c",
            "passed": True,
        }
        (trials / "results.jsonl").write_text(json.dumps(old_line) + "\n")
        options = ("--skill", "garden", "--model", "test/model")
        run_trials(tmp_path, "-n", "1", *options, answers=("noon",), cwd=repo)
        run_trials(
            tmp_path,
            "-n",
            "2",
            *options,
            "--without",
            answers=("I water at dawn.",),
            cwd=repo,
        )

        result = run_trials(tmp_path, "--last-validated")

        results = read_results(trials)[1:]
        new_runs = [r for r in results if r["skill_text"] == "new"]
        rules = new_runs[-1]["rules_hash"]
        today = datetime.date.today().isoformat()
        assert result.stdout.splitlines() == [
            f"garden opencode {today} test/model 2/2 rules {rules}"
        ]

    def test_cut_short_log_line_is_skipped(self, tmp_path: Path) -> None:
        """Read past a saved line cut short, so later runs still run.

        The weekly timer runs unattended, and a run killed while writing
        leaves half a line at the end of ``results.jsonl``. One such line
        must not break every later run.
        """
        repo = make_skill_checkout(tmp_path)
        trials = tmp_path / "trials"
        trials.mkdir()
        old_line = {
            "case": "stale-ask",
            "model": "test/model",
            "variant": None,
            "rules_hash": "4f1c2a9e0b7d",
            "case_hash": "9d8e7f6a5b4c",
            "passed": True,
        }
        (trials / "results.jsonl").write_text(
            json.dumps(old_line) + '\n{"case": "stale'
        )

        result = run_trials(
            tmp_path,
            "--skill",
            "garden",
            "-n",
            "1",
            "--without",
            "--model",
            "test/model",
            answers=("I water at dawn.",),
            cwd=repo,
        )

        lines = (trials / "results.jsonl").read_text().splitlines()
        assert result.returncode == 0, result.stderr
        assert lines[1] == '{"case": "stale'
        runs = [json.loads(line) for line in lines[2:]]
        assert json.loads(lines[0]) == old_line
        assert [run["case"] for run in runs] == ["water-time"] * 2

    @pytest.mark.parametrize(
        ("env", "reason"),
        [
            pytest.param(
                {"FAKE_AGY_STATUS": "ERROR"},
                "agy status ERROR",
                id="error-status",
            ),
            pytest.param(
                {"FAKE_AGY_RAW": "not json"},
                "agy printed no JSON",
                id="invalid-json",
            ),
        ],
    )
    def test_agy_failure_records_reason_skips_reuse(
        self, tmp_path: Path, env: dict, reason: str
    ) -> None:
        """Record why an agy call failed and never reuse its run.

        A failed call holds no answer, so reusing it would report the
        case as failing with no skill on every later comparison.
        """
        repo = make_skill_checkout(tmp_path)
        flags = ("-n", "1", "--skill", "garden", "--without")
        flags += ("--harness", "agy", "--model", "test-model")
        run_trials(tmp_path, *flags, cwd=repo, env=env)

        again = run_trials(tmp_path, *flags, cwd=repo)

        results = read_results(tmp_path / "trials")
        assert results[1]["reasons"] == [reason]
        skill_texts = [r["skill_text"] for r in results]
        assert skill_texts == ["new", "none", "new", "none"]
        assert "saved" not in again.stdout.splitlines()[0]

    def test_agy_reuses_saved_none_runs(
        self, tmp_path: Path
    ) -> None:
        """Reuse a saved no-skill agy run for the same case and model.

        Each agy call spends quota, and a no-skill run depends only on
        its inputs, so a bug that stopped agy reuse would pay for the
        same evidence on every ``--without`` run.
        """
        repo = make_skill_checkout(tmp_path)
        flags = ("-n", "1", "--skill", "garden", "--without")
        flags += ("--harness", "agy", "--model", "test-model")
        run_trials(tmp_path, *flags, cwd=repo)

        again = run_trials(tmp_path, *flags, cwd=repo)

        assert "none 0/1 saved" in again.stdout

    def test_saved_runs_isolate_different_harnesses(
        self, tmp_path: Path
    ) -> None:
        """Reuse no-skill runs only from the same harness.

        Each harness wraps the prompt in its own way, so a run from one
        is no evidence for the other.
        """
        repo = make_skill_checkout(tmp_path)
        options = ("-n", "1", "--skill", "garden", "--without")
        options += ("--model", "test-model")
        run_trials(tmp_path, *options, "--harness", "opencode", cwd=repo)

        again = run_trials(tmp_path, *options, "--harness", "agy", cwd=repo)

        assert again.returncode == 0, again.stderr
        assert "saved" not in again.stdout.splitlines()[0]

    def test_legacy_saved_runs_default_to_opencode(
        self, tmp_path: Path
    ) -> None:
        """Treat saved lines with no harness as OpenCode runs.

        Every line written before ``--harness`` ran on OpenCode, so
        missing the field must not throw away those saved runs or split
        a skill's ``--last-validated`` line in two.
        """
        repo = make_skill_checkout(tmp_path)
        options = ("-n", "1", "--skill", "garden", "--without")
        run_trials(tmp_path, *options, cwd=repo)
        trials = tmp_path / "trials"
        legacy = []
        for run in read_results(trials):
            del run["harness"], run["harness_version"]
            legacy.append(json.dumps(run) + "\n")
        (trials / "results.jsonl").write_text("".join(legacy))

        again = run_trials(tmp_path, *options, cwd=repo)
        last = run_trials(tmp_path, "--last-validated")

        assert "none 0/1 saved" in again.stdout
        lines = last.stdout.splitlines()
        assert len(lines) == 1, last.stderr
        assert lines[0].startswith("garden opencode ")

    def test_last_validated_reports_each_harness(
        self, tmp_path: Path
    ) -> None:
        """Print one last-call line per skill and harness.

        A skill can pass on one harness and fail on the other, so one
        line per skill would hide whichever call ran first.
        """
        repo = make_skill_checkout(tmp_path)
        options = ("-n", "1", "--skill", "garden")
        run_trials(
            tmp_path,
            *options,
            "--model",
            "test/model",
            answers=("I water at dawn.",),
            cwd=repo,
        )
        run_trials(
            tmp_path,
            *options,
            "--harness",
            "agy",
            "--model",
            "test-model",
            answers=("noon",),
            cwd=repo,
        )

        result = run_trials(tmp_path, "--last-validated")

        rules = read_results(tmp_path / "trials")[-1]["rules_hash"]
        today = datetime.date.today().isoformat()
        assert result.stdout.splitlines() == [
            f"garden agy {today} test-model 0/1 rules {rules}",
            f"garden opencode {today} test/model 1/1 rules {rules}",
        ]


class TestGate:
    """``--gate``, which blocks a merge on a failing correction case."""

    @pytest.mark.parametrize(
        ("answers", "code", "last"),
        [
            pytest.param(
                ("dawn", "dawn", "noon"),
                0,
                "total 2/3",
                id="one-of-three-fails",
            ),
            pytest.param(
                ("dawn", "noon", "noon"),
                1,
                "blocked: water-time new 1/3",
                id="two-of-three-fail",
            ),
        ],
    )
    def test_gate_blocks_only_on_failed_majority(
        self, tmp_path: Path, answers: tuple[str, ...], code: int, last: str
    ) -> None:
        """Exit 1 when a correction case fails 2 of 3 runs, not 1 of 3.

        Model output varies, so the user chose to block only on a
        failed majority. Blocking on one failed run would stop good
        merges, and missing two would let a broken correction merge.
        The merge check shows its output's last line, so the blocked
        line must come last.
        """
        repo = make_skill_checkout(
            tmp_path, correction=True, good="dawn", bad="noon"
        )

        result = run_trials(
            tmp_path,
            "--skill",
            "garden",
            "--gate",
            answers=answers,
            cwd=repo,
        )

        assert result.returncode == code, result.stderr
        assert result.stdout.splitlines()[-1].startswith(last)

    def test_gate_skips_cases_not_from_corrections(
        self, tmp_path: Path
    ) -> None:
        """Run no case without ``correction``, so it cannot block a merge.

        The user chose that only cases made from their corrections may
        block. Running the others in the merge check would also spend
        minutes on cases the weekly run covers.
        """
        repo = make_skill_checkout(tmp_path)

        result = run_trials(
            tmp_path,
            "--skill",
            "garden",
            "--gate",
            answers=("noon",),
            cwd=repo,
        )

        assert result.returncode == 0, result.stderr
        assert result.stdout == "trials: no cases to run\n"
        assert not (tmp_path / "calls.jsonl").exists()
