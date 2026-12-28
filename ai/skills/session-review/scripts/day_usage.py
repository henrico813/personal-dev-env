"""Print one day's tokens and list-price cost across all sessions.

Reads every model step created on one local day, in every agent
program, through ``hub usage``, and prints a total, one line per model
and the costliest sessions. Read ``report_day`` first.

Example:
    python3 ~/.agents/skills/session-review/scripts/day_usage.py
    python3 day_usage.py --date 2026-11-24
"""

import argparse
import sys
from datetime import date

from prices import ListPrices, describe_missing_models
from session_source import HubError, list_day_usage
from usage_cost import (
    PriceList,
    Usage,
    calculate_step_cost,
    describe_cost,
)

SESSIONS_SHOWN = 10


def report_day(usages: list[Usage], prices: PriceList, day: date) -> list[str]:
    """Build the usage lines for the model steps of ``day``.

    Args:
        usages: Every model step created on ``day``.
        prices: Where each step's prices come from.
        day: The local calendar day the steps belong to.

    Returns:
        A day line, the cost line, one line per model, then the
        costliest sessions.
    """
    models: dict[str, list] = {}
    sessions: dict[str, list] = {}
    for usage in usages:
        priced = calculate_step_cost(usage, prices)
        dollars = sum(priced.values()) if priced else 0.0
        name = f"{usage.provider}/{usage.model}"
        if name not in models:
            models[name] = [0, 0, 0.0, describe_price_kind(usage, prices)]
        totals = models[name]
        totals[0] += 1
        totals[1] += sum(
            usage.tokens.get(kind, 0)
            for kind in ("cache write", "cache read", "uncached")
        )
        totals[2] += dollars
        sessions.setdefault(usage.session, [usage.title, 0.0])[1] += dollars
    lines = [
        f"day {day.isoformat()}, model steps {len(usages):,},"
        f" sessions {len(sessions)}",
        describe_cost(usages, prices) + describe_missing_models(),
        "by model",
    ]
    for name, (count, read, dollars, kind) in sorted(
        models.items(), key=lambda item: -item[1][2]
    ):
        cost = kind or f"${dollars:,.2f}"
        lines.append(
            f"  {name} steps {count:,} tokens read {read:,} cost {cost}"
        )
    lines.append("costliest sessions")
    ranked = sorted(sessions.items(), key=lambda item: -item[1][1])
    for session, (title, dollars) in ranked[:SESSIONS_SHOWN]:
        lines.append(f"  {session} ${dollars:,.2f} {title[:60]}".rstrip())
    return lines


def describe_price_kind(usage: Usage, prices: PriceList) -> str:
    """Return ``unpriced`` or ``free`` for a step's model, else ``""``.

    A free model is one whose rates are all zero, such as a local one.
    """
    rates = prices.find_rates(usage.provider, usage.model)
    if rates is None:
        return "unpriced"
    return "" if any(rates.values()) else "free"


def main() -> None:
    """Print the day's lines, or exit 1 with a reason on stderr."""
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--date",
        type=date.fromisoformat,
        default=date.today(),
        help="local day as YYYY-MM-DD; defaults to today",
    )
    args = parser.parse_args()
    try:
        usages = list_day_usage(args.date)
    except HubError as error:
        sys.exit(str(error))
    print("\n".join(report_day(usages, ListPrices(), args.date)))


if __name__ == "__main__":
    main()
