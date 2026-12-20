"""Look up the list prices of models, for the cost lines.

``ListPrices`` prices a model from OpenCode's models.json, then from
``LISTED_PRICES``. Steps of every agent program are priced here, since
a model's price does not depend on the program that ran it.
"""

import json
from functools import cache
from pathlib import Path

from usage_cost import TOKEN_KINDS

MODELS = Path.home() / ".cache/opencode/models.json"
# Maps each provider with no prices of its own to the provider whose
# prices apply.
PRICE_FALLBACK = {
    "claude-code": "anthropic",
    "claude-bridge": "anthropic",
    "openai-codex": "openai",
}
# Anthropic list prices per million tokens for models that models.json
# lacks; models.json wins once it lists them. Sonnet 5.5's prices come
# from third-party pages that quote Anthropic's pricing page.
LISTED_PRICES = {
    ("anthropic", "claude-fable-5-2"): {
        "cache write": 10.0,
        "cache read": 0.2,
        "uncached": 8.0,
        "output": 40.0,
    },
    ("anthropic", "claude-sonnet-5-5"): {
        "cache write": 2.5,
        "cache read": 0.1,
        "uncached": 2.0,
        "output": 10.0,
    },
}
# Providers of models that run locally and cost nothing.
LOCAL_PROVIDERS = {"goog"}


class ListPrices:
    """List prices of models, from models.json and ``LISTED_PRICES``."""

    def find_rates(self, provider: str, model: str) -> dict[str, float] | None:
        """Return a model's list prices per million tokens.

        Only the model's own provider counts, plus the provider that
        ``PRICE_FALLBACK`` names for it, such as Anthropic for
        claude-code, since other providers list the same ID at other
        prices. An ID suffix such as ``[1m]`` is tried without it too.
        ``LISTED_PRICES`` fills in models that models.json lacks, and a
        model of ``LOCAL_PROVIDERS`` gets zero rates.

        Args:
            provider: Provider ID, such as ``claude-code``.
            model: Model ID, such as ``claude-opus-5-5[1m]``.

        Returns:
            Prices keyed by ``TOKEN_KINDS``, or None when the model has
            no price.
        """
        if provider in LOCAL_PROVIDERS:
            return {kind: 0.0 for kind in TOKEN_KINDS}
        for name in (provider, PRICE_FALLBACK.get(provider)):
            listed = (load_models().get(name) or {}).get("models") or {}
            for candidate in (model, model.split("[")[0]):
                cost = (listed.get(candidate) or {}).get("cost")
                if cost:
                    return {
                        "cache write": cost.get("cache_write", 0),
                        # Some models list no cache read price; reads
                        # then cost the same as uncached input.
                        "cache read": cost.get(
                            "cache_read", cost.get("input", 0)
                        ),
                        "uncached": cost.get("input", 0),
                        "output": cost.get("output", 0),
                    }
        for name in (provider, PRICE_FALLBACK.get(provider)):
            listed_rates = LISTED_PRICES.get((name, model.split("[")[0]))
            if listed_rates:
                return listed_rates
        return None


def describe_missing_models() -> str:
    """Return ``, no model list at <path>`` when models.json is missing.

    Every program's prices and windows come from that file, so a line
    that lacks them says why. Returns an empty string when it exists.
    """
    if MODELS.is_file():
        return ""
    return f", no model list at {MODELS}"


@cache
def load_models() -> dict:
    """Return OpenCode's model list, or an empty dict when it is missing.

    The file is about 5 MB, so it is parsed once per run.
    """
    if not MODELS.is_file():
        return {}
    return json.loads(MODELS.read_text())
