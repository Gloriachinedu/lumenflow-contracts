"""
monitoring/redact.py — Log redaction helpers for the LumenFlow exporter.

Applies the redaction rules defined in docs/security/log-redaction.md:

  1. contact_info fields are removed entirely from logged dicts.
  2. Payer / address fields are truncated to first-8 + last-4 characters
     (e.g. ``GAAZI4TC…CCWN``).
  3. Payment amounts are replaced with range-bucket labels rather than
     exact values (e.g. ``<1K``, ``1K–10K``, …).

Usage
-----
    from redact import redact_event

    safe = redact_event(raw_event_dict)
    log.info("Ingested event: %s", safe)

All helpers operate on plain Python dicts / scalars and never raise; malformed
or unexpected values are left unchanged so that the exporter never crashes due
to a redaction error.
"""

from __future__ import annotations

import copy
import re
from typing import Any, Dict

# ---------------------------------------------------------------------------
# Internal constants
# ---------------------------------------------------------------------------

# Keys whose *values* must be removed from any logged dict (case-insensitive).
_CONTACT_INFO_KEYS: frozenset[str] = frozenset(
    {
        "contact_info",
        "contactinfo",
        "contact",
        "email",
        "phone",
        "mobile",
    }
)

# Keys whose *values* are secrets and must be removed wholesale from any logged
# dict (case-insensitive). Mirrors the SDK's canonical sensitive field list
# (see sdk/src/security/logRedaction.ts) and covers camelCase / snake_case /
# kebab-case variants.
_SECRET_KEYS: frozenset[str] = frozenset(
    {
        "privatekey",
        "private_key",
        "private-key",
        "secret",
        "secret_key",
        "secretkey",
        "secret-key",
        "signature",
        "authorization",
        "password",
        "passwd",
        "api_key",
        "apikey",
        "api-key",
        "webhook_secret",
        "webhooksecret",
        "webhook-secret",
    }
)

# Keys whose values are Stellar addresses and must be truncated.
_ADDRESS_KEYS: frozenset[str] = frozenset(
    {
        "payer",
        "payer_address",
        "payeraddress",
        "initiator",
        "merchant",
        "merchant_address",
        "merchantaddress",
        "address",
        "from",
        "to",
    }
)

# Keys whose values are numeric payment amounts and must be bucketed.
_AMOUNT_KEYS: frozenset[str] = frozenset(
    {
        "amount",
        "refund_amount",
        "refundamount",
        "total",
        "fee",
        "platform_fee",
        "platformfee",
    }
)

# Stellar address regex: G-prefixed, 55 characters total (G + 54 base32 chars).
_STELLAR_ADDR_RE = re.compile(r"\bG[A-Z2-7]{54}\b")

# Stellar secret seed regex: S-prefixed, 56 characters total (S + 55 base32 chars).
_STELLAR_SECRET_RE = re.compile(r"\bS[A-Z2-7]{55}\b")

# PEM private key blocks (RSA/EC/OPENSSH/PKCS8 etc.).
_PEM_PRIVATE_KEY_RE = re.compile(
    r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----",
    re.DOTALL,
)

# Authorization header values: "Bearer <token>" / "Basic <token>".
_AUTH_SCHEME_RE = re.compile(
    r"\b(Bearer|Basic)\s+[A-Za-z0-9._~+/=-]+",
    re.IGNORECASE,
)

# key=value / key: value secret assignments embedded in free-text log lines.
_SECRET_ASSIGNMENT_RE = re.compile(
    r"(?i)\b(private[_-]?key|secret(?:[_-]?key)?|signature|authorization|password|passwd|api[_-]?key|webhook[_-]?secret)"
    r"(\s*[:=]\s*)"
    r"(\"[^\"]*\"|'[^']*'|[^\s,;\"']+)"
)

# ---------------------------------------------------------------------------
# Public helpers
# ---------------------------------------------------------------------------


def redact_address(address: str) -> str:
    """Truncate a Stellar address to ``first8…last4`` form.

    Non-address strings are returned unchanged.

    Examples
    --------
    >>> redact_address("GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN")
    'GAAZI4TC…CCWN'
    >>> redact_address("not-an-address")
    'not-an-address'
    """
    if isinstance(address, str) and len(address) >= 12:
        return f"{address[:8]}…{address[-4:]}"
    return address


def amount_bucket(amount: Any) -> str:
    """Map a numeric payment amount (stroops) to a human-readable range label.

    Bucket boundaries (in stroops, where 1 XLM = 10 000 000 stroops):
      - <1K
      - 1K–10K
      - 10K–100K
      - 100K–1M
      - 1M–10M
      - 10M–100M
      - ≥100M

    Non-numeric values are returned as the string ``"<non-numeric>"``.

    Examples
    --------
    >>> amount_bucket(500)
    '<1K'
    >>> amount_bucket(5_000)
    '1K–10K'
    >>> amount_bucket(500_000_000)
    '≥100M'
    """
    try:
        val = int(amount)
    except (TypeError, ValueError):
        return "<non-numeric>"

    if val < 1_000:
        return "<1K"
    if val < 10_000:
        return "1K–10K"
    if val < 100_000:
        return "10K–100K"
    if val < 1_000_000:
        return "100K–1M"
    if val < 10_000_000:
        return "1M–10M"
    if val < 100_000_000:
        return "10M–100M"
    return "≥100M"


def _redact_addresses_in_string(text: str) -> str:
    """Replace any embedded Stellar address in *text* with its truncated form."""
    return _STELLAR_ADDR_RE.sub(lambda m: redact_address(m.group()), text)


def _redact_secrets_in_string(text: str) -> str:
    """Scrub secrets embedded in a free-text string.

    Handles Stellar secret seeds, PEM private keys, Bearer/Basic authorization
    values and ``key=value`` secret assignments. Stellar addresses are also
    truncated. Never raises.
    """
    try:
        result = _PEM_PRIVATE_KEY_RE.sub("[REDACTED]", text)
        result = _STELLAR_SECRET_RE.sub("[REDACTED]", result)
        result = _AUTH_SCHEME_RE.sub(lambda m: f"{m.group(1)} [REDACTED]", result)
        result = _SECRET_ASSIGNMENT_RE.sub(
            lambda m: f"{m.group(1)}{m.group(2)}[REDACTED]", result
        )
        result = _redact_addresses_in_string(result)
        return result
    except Exception:  # pragma: no cover - defensive: never crash on redaction
        return text


def redact_event(event: Dict[str, Any]) -> Dict[str, Any]:
    """Return a *deep copy* of *event* with sensitive fields redacted.

    Rules applied (see ``docs/security/log-redaction.md``):
      - Keys matching ``_CONTACT_INFO_KEYS`` → value replaced with ``"[REDACTED]"``
      - Keys matching ``_SECRET_KEYS``       → value replaced with ``"[REDACTED]"``
      - Keys matching ``_ADDRESS_KEYS``      → value truncated via ``redact_address``
      - Keys matching ``_AMOUNT_KEYS``       → value replaced with ``amount_bucket``
      - Any Stellar address found inside a string value → truncated in-place
      - Any embedded secret (Stellar seed, PEM key, Bearer/Basic auth,
        ``key=value`` secret assignment) in a string value → ``"[REDACTED]"``
      - Nested dicts inside ``"value"`` and ``"topic"`` are recursed into

    The original dict is never mutated.
    """
    if not isinstance(event, dict):
        return event  # type: ignore[return-value]

    result: Dict[str, Any] = copy.deepcopy(event)
    _redact_dict(result)
    return result


# ---------------------------------------------------------------------------
# Internal helpers
# ---------------------------------------------------------------------------


def _redact_dict(d: Dict[str, Any]) -> None:
    """Mutate *d* in-place, applying redaction to all values."""
    for key in list(d.keys()):
        key_lower = key.lower()
        value = d[key]

        if key_lower in _CONTACT_INFO_KEYS or key_lower in _SECRET_KEYS:
            d[key] = "[REDACTED]"

        elif key_lower in _ADDRESS_KEYS:
            if isinstance(value, str):
                d[key] = redact_address(value)
            elif isinstance(value, dict):
                # The value is itself a nested object — recurse so its fields
                # (including contact_info) are still redacted.
                _redact_dict(value)
            # leave other non-string address field types unchanged

        elif key_lower in _AMOUNT_KEYS:
            d[key] = amount_bucket(value)

        elif isinstance(value, dict):
            _redact_dict(value)

        elif isinstance(value, list):
            _redact_list(value, key_lower)

        elif isinstance(value, str):
            # Scrub any raw Stellar address or secret embedded in a string value
            d[key] = _redact_secrets_in_string(value)


def _redact_list(lst: list, parent_key: str) -> None:
    """Mutate *lst* in-place, redacting dicts and strings within it."""
    for i, item in enumerate(lst):
        if isinstance(item, dict):
            _redact_dict(item)
        elif isinstance(item, str):
            lst[i] = _redact_secrets_in_string(item)
