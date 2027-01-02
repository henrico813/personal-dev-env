"""Behavior tests for the generated skills page and the ai/docs index.

The skills page, ai/docs/reference/skills.md, comes from each
SKILL.md's frontmatter by the pde-repo skill's build_skills_reference.py.
Most tests run that script on a small skill tree in a temporary folder,
as an agent runs it after a skill change.
"""

import re
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / ".agents/skills/pde-repo/scripts/build_skills_reference.py"
PAGE = Path("ai/docs/reference/skills.md")


def run_script(
    root: Path | None, *args: str, cwd: Path | None = None
) -> subprocess.CompletedProcess:
    """Run the build script on the tree at root.

    Args:
        root: The tree's top folder, passed as --root. None leaves
            --root out, so the script finds its own checkout.
        args: More arguments, such as --check.
        cwd: The folder to run the script in, or None for this one.

    Returns:
        The finished process, with stdout and stderr as text.
    """
    root_args = [] if root is None else ["--root", str(root)]
    return subprocess.run(
        [sys.executable, str(SCRIPT), *root_args, *args],
        capture_output=True,
        text=True,
        cwd=cwd,
    )


def write_skill(root: Path, folder: str, frontmatter: str) -> Path:
    """Write a SKILL.md with the given frontmatter lines under root.

    Args:
        root: The tree's top folder.
        folder: The skill's folder from root, such as ``ai/skills/demo``.
        frontmatter: The lines between the two ``---`` lines.

    Returns:
        The path of the new SKILL.md.
    """
    path = root / folder / "SKILL.md"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(f"---\n{frontmatter}---\n\n# Demo\n")
    return path


@pytest.fixture
def tree(tmp_path: Path) -> Path:
    """A checkout top with empty ai/AGENTS.md and top AGENTS.md files.

    Args:
        tmp_path: pytest's temporary folder for this test.

    Returns:
        The folder, ready for write_skill.
    """
    (tmp_path / "ai").mkdir()
    (tmp_path / "ai/AGENTS.md").write_text("")
    (tmp_path / "AGENTS.md").write_text("")
    return tmp_path


class TestRepositoryDocs:
    """The checked-in docs match the skills and link every page."""

    def test_check_without_root_passes_on_checkout(
        self, tmp_path: Path
    ) -> None:
        """The committed skills page matches every SKILL.md in the checkout.

        A skill change that skips the page would leave readers with a
        stale list, so CI fails here until the page is written again.
        It runs from another folder with no --root, as pde-repo tells
        agents to run it, so a wrong default checkout fails too.
        """
        result = run_script(None, "--check", cwd=tmp_path)

        assert result.returncode == 0, result.stdout + result.stderr

    def test_readme_links_resolve_and_cover_pages(self) -> None:
        """The ai/docs README links each page, and each link resolves.

        The README is how a reader finds a page, so a page it does not
        link is lost, and a broken link sends the reader nowhere.
        """
        docs = ROOT / "ai/docs"
        readme = (docs / "README.md").read_text()
        links = re.findall(r"\]\(([^)#\s]+)", readme)
        local_links = [link for link in links if "://" not in link]
        targets = {(docs / link).resolve() for link in local_links}
        pages = {
            page.resolve()
            for page in docs.rglob("*.md")
            if page.name != "README.md"
        }

        assert sorted(str(page) for page in pages - targets) == []
        assert [str(t) for t in sorted(targets) if not t.exists()] == []


class TestBuildSkillsReference:
    """The build script turns frontmatter into one table row per skill."""

    def test_parse_frontmatter_keeps_whole_first_sentence(
        self, tree: Path
    ) -> None:
        """Each YAML form of a description gives its whole first sentence.

        Skills use plain, quoted and ``>-`` descriptions that wrap over
        lines, and some name files such as ``tests/layers.rs``. A cut
        at the wrong period or a lost line gives a wrong summary.
        """
        write_skill(
            tree,
            "ai/skills/folded",
            "name: folded\ndescription: >-\n  Fixes a\n"
            "  tests/layers.rs failure. More.\n",
        )
        write_skill(
            tree,
            "ai/skills/plain",
            "name: plain\ndescription: Reviews .tf and\n"
            "  .tofu files. More.\n",
        )
        write_skill(
            tree,
            "ai/skills/single",
            "name: single\ndescription: 'Reads the plan''s steps. More.'\n",
        )
        write_skill(
            tree,
            "ai/skills/double",
            'name: double\ndescription: "Says \\"done\\" once."\n',
        )

        result = run_script(tree)

        assert result.returncode == 0, result.stderr
        page = (tree / PAGE).read_text()
        assert (
            "| `folded` | no | `description only` | Fixes a "
            "tests/layers.rs failure. |" in page
        )
        assert "| Reviews .tf and .tofu files. |" in page
        assert "| Reads the plan's steps. |" in page
        assert '| Says "done" once. |' in page

    def test_renderer_escapes_pipes_and_marks_workflows(
        self, tree: Path
    ) -> None:
        """A ``|`` in a summary is escaped, and a workflow skill shows yes.

        An unescaped ``|`` splits the row into extra cells, and the
        Workflow column tells a reader which skills Vibe leaves out.
        """
        write_skill(
            tree,
            "ai/skills/runner",
            "name: runner\ndescription: Runs a | b jobs.\nmetadata:\n"
            '  pde-workflow: "true"\n',
        )

        result = run_script(tree)

        assert result.returncode == 0, result.stderr
        page = (tree / PAGE).read_text()
        assert (
            "| `runner` | yes | `description only` | Runs a \\| b jobs. |"
            in page
        )

    @pytest.mark.parametrize(
        "frontmatter",
        [
            pytest.param("description: No name.\n", id="missing-name"),
            pytest.param("name: broken\n", id="missing-description"),
            pytest.param(
                "name: other\ndescription: Fine.\n",
                id="name-differs-from-folder",
            ),
        ],
    )
    def test_bad_frontmatter_reports_path_writes_nothing(
        self, tree: Path, frontmatter: str
    ) -> None:
        """A SKILL.md the page cannot use stops the script before it writes.

        The agent needs the broken file's path to fix it, and a page
        written without that skill, or under a name no folder has,
        would hide the problem.
        """
        write_skill(tree, "ai/skills/broken", frontmatter)

        result = run_script(tree)

        assert result.returncode == 2
        assert "ai/skills/broken/SKILL.md" in result.stderr
        assert not (tree / PAGE).exists()

    def test_check_mode_reports_drift_without_writing(
        self, tree: Path
    ) -> None:
        """--check prints the stale rows as a diff, exits 1, writes nothing.

        The diff tells the agent what changed, and CI must not pass
        because the check quietly wrote a fresh page.
        """
        skill = write_skill(
            tree, "ai/skills/demo", "name: demo\ndescription: Old.\n"
        )
        run_script(tree)
        skill.write_text("---\nname: demo\ndescription: New.\n---\n")

        result = run_script(tree, "--check")

        assert result.returncode == 1
        assert "-| `demo` | no | `description only` | Old. |" in result.stdout
        assert "+| `demo` | no | `description only` | New. |" in result.stdout
        assert "Old." in (tree / PAGE).read_text()

    def test_routing_names_agents_file_mentioning_skill(
        self, tree: Path
    ) -> None:
        """Each table's Routing cell names the AGENTS.md that names it.

        A global skill is checked against ai/AGENTS.md and a repo-local
        one against the top AGENTS.md. Pairing the wrong file with a
        folder gives every row a wrong cell, and the committed-page test
        cannot see it, since it reads the same wrong output.
        """
        write_skill(
            tree, "ai/skills/routed", "name: routed\ndescription: Routed.\n"
        )
        write_skill(
            tree, ".agents/skills/local", "name: local\ndescription: Local.\n"
        )
        (tree / "ai/AGENTS.md").write_text("Load `routed` for this.\n")
        (tree / "AGENTS.md").write_text("Load `local` here.\n")

        result = run_script(tree)

        assert result.returncode == 0, result.stderr
        page = (tree / PAGE).read_text()
        assert "| `routed` | no | `ai/AGENTS.md` | Routed. |" in page
        assert "| `local` | `AGENTS.md` | Local. |" in page
