"""Fixtures shared by the tests that start a model."""

import os
import subprocess
import sys
from pathlib import Path

import pytest

AI = Path(__file__).resolve().parents[1]
ROUTE = AI / "skills/model-routing/scripts/pde_route.py"


@pytest.fixture(scope="session")
def eval_model() -> str:
    """The model a test starts: ``EVAL_MODEL``, else the eval-model kind."""
    if os.environ.get("EVAL_MODEL"):
        return os.environ["EVAL_MODEL"]
    command = [sys.executable, str(ROUTE), "default", "eval-model"]
    result = subprocess.run(
        command,
        check=True,
        capture_output=True,
        text=True,
    )
    return result.stdout.strip()
