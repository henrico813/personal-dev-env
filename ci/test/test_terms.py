"""Tests for the approval steps of ci/terms, which change the scan's lists."""

import json
import os
import shutil
import stat
import subprocess
import tempfile
import unittest

SCRIPT = os.path.join(
    os.path.dirname(os.path.abspath(__file__)),
    "..",
    "terms",
)

# Stands in for gh. It names the repository, lists PRIVATE_ALLOWED as set,
# and records each secret it sets, with its value, and each it deletes.
FAKE_GH = """#!/usr/bin/env bash
case "$1 $2" in
"repo view") echo octo/demo ;;
"secret set") printf '%s %s\\n%s\\n' "$3" "$*" "$(cat)" >> "$GH_LOG" ;;
"secret list") echo PRIVATE_ALLOWED ;;
"secret delete") echo "$*" >> "$GH_LOG" ;;
*) exit 1 ;;
esac
"""


@unittest.skipUnless(
    shutil.which("sops") and shutil.which("age-keygen"),
    "needs sops and age-keygen",
)
class TestTermsApproval(unittest.TestCase):
    """The approval steps, with real sops lists and a fake gh."""

    def setUp(self):
        """Make a scratch age key, an encrypted list file and a fake gh."""
        self.folder = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.folder)
        key = os.path.join(self.folder, "key.txt")
        subprocess.run(
            ["age-keygen", "-o", key], check=True, capture_output=True
        )
        recipient = subprocess.run(
            ["age-keygen", "-y", key],
            check=True,
            capture_output=True,
            text=True,
        ).stdout.strip()
        self.terms_file = os.path.join(self.folder, "terms.sops.yaml")
        lists = {
            "private_terms": ["zorblax"],
            "private_patterns": ["moon ?base"],
            "allowed_terms": ["quillfeather"],
        }
        with open(self.terms_file, "w", encoding="utf-8") as out:
            subprocess.run(
                [
                    "sops",
                    "--encrypt",
                    "--age",
                    recipient,
                    "--input-type",
                    "json",
                    "--output-type",
                    "yaml",
                    "/dev/stdin",
                ],
                input=json.dumps(lists),
                stdout=out,
                check=True,
                text=True,
            )
        fake_gh = os.path.join(self.folder, "gh")
        with open(fake_gh, "w", encoding="utf-8") as gh_file:
            gh_file.write(FAKE_GH)
        os.chmod(fake_gh, stat.S_IRWXU)
        self.gh_log = os.path.join(self.folder, "gh.log")
        self.environment = {
            **os.environ,
            "PATH": self.folder + os.pathsep + os.environ["PATH"],
            "GH_LOG": self.gh_log,
            "PDE_PRIVATE_TERMS_FILE": self.terms_file,
            "SOPS_AGE_KEY_FILE": key,
        }

    def call_terms(self, step, message):
        """Return the reply of `terms approval STEP` to MESSAGE."""
        result = subprocess.run(
            ["bash", SCRIPT, "approval", step],
            input=json.dumps({"protocol": 1, **message}),
            env=self.environment,
            cwd=self.folder,
            capture_output=True,
            check=True,
            text=True,
        )
        return json.loads(result.stdout)

    def read_lists(self):
        """Return the decrypted lists in the scratch file."""
        plain = subprocess.run(
            ["sops", "--decrypt", "--output-type", "json", self.terms_file],
            env=self.environment,
            capture_output=True,
            check=True,
            text=True,
        ).stdout
        return json.loads(plain)

    def read_gh_log(self):
        """Return what the fake gh recorded."""
        with open(self.gh_log, encoding="utf-8") as log:
            return log.read()

    def test_prepare_card_names_repository_and_term(self):
        """The card shows the change, the repository and the whole term.

        The user decides from the popup and phone lines, so a card that
        hides the repository or the term asks for a blind yes.
        """
        reply = self.call_terms(
            "prepare",
            {
                "action": "add",
                "input": {"list": "allow", "term": " zorblaxian "},
            },
        )

        card = reply["card"]
        self.assertEqual(
            (card["tool"], card["action"], card["target"]),
            ("Terms", "add", "to allow"),
        )
        self.assertEqual(card["where"], "octo/demo")
        self.assertEqual(card["subject"], "zorblaxian")
        self.assertEqual(card["phone"], "ask")
        self.assertEqual(
            reply["payload"],
            {
                "action": "add",
                "list": "allow",
                "term": "zorblaxian",
                "repo": "octo/demo",
            },
        )

    def test_prepare_refuses_term_with_three_quotes(self):
        """A term with three single quotes is refused before the user sees it.

        ci/scan cannot put such a term in its rules and exits 2, so one
        approved term would stop every scan, CI included.
        """
        term = "a" + "'" * 3 + "b"

        reply = self.call_terms(
            "prepare",
            {"action": "add", "input": {"list": "block", "term": term}},
        )

        self.assertIn("three single quotes", reply["refused"])
        self.assertNotIn("card", reply)

    def test_run_add_updates_list_and_secret(self):
        """An approved add lands in the file and in the repository's secret.

        CI reads only the secrets, so a change that stays on this PC
        leaves CI scanning with the old lists.
        """
        payload = {
            "action": "add",
            "list": "allow",
            "term": "zorblaxian",
            "repo": "octo/demo",
        }

        reply = self.call_terms("run", {"action": "add", "payload": payload})

        self.assertEqual(reply["exit"], 0, reply.get("output"))
        lists = self.read_lists()
        self.assertEqual(
            lists["allowed_terms"], ["quillfeather", "zorblaxian"]
        )
        self.assertEqual(lists["private_terms"], ["zorblax"])
        self.assertIn(
            "PRIVATE_ALLOWED secret set PRIVATE_ALLOWED --repo octo/demo\n"
            "quillfeather\nzorblaxian\n",
            self.read_gh_log(),
        )

    def test_run_remove_last_allowed_deletes_secret(self):
        """Removing the last allowed word deletes the CI secret.

        gh cannot set an empty secret, so a kept secret would let CI pass
        a word the user took off the list.
        """
        payload = {
            "action": "remove",
            "list": "allow",
            "term": "QuillFeather",
            "repo": "octo/demo",
        }

        reply = self.call_terms(
            "run", {"action": "remove", "payload": payload}
        )

        self.assertEqual(reply["exit"], 0, reply.get("output"))
        self.assertEqual(self.read_lists()["allowed_terms"], [])
        self.assertIn(
            "secret delete PRIVATE_ALLOWED --repo octo/demo",
            self.read_gh_log(),
        )


if __name__ == "__main__":
    unittest.main()
