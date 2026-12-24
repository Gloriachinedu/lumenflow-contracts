#!/usr/bin/env bash
set -euo pipefail

# check-pii-tags.sh
# Verifies that every source file tagged with the PII data classification marker
# has a matching reviewer entry in .github/CODEOWNERS.
#
# Tag format: // DATA: PII - see docs/data-classification.md

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CODEOWNERS_FILE="${REPO_ROOT}/.github/CODEOWNERS"
TAG_PATTERN='DATA: PII - see docs/data-classification\.md'

if [[ ! -f "${CODEOWNERS_FILE}" ]]; then
  echo "ERROR: CODEOWNERS file not found at ${CODEOWNERS_FILE}" >&2
  exit 1
fi

# Collect all tagged source files (relative to repo root).
tagged_files=()
while IFS= read -r file; do
  [[ -z "${file}" ]] && continue
  tagged_files+=("${file}")
done < <(
  cd "${REPO_ROOT}" && \
  grep -rlE --include='*.ts' --include='*.tsx' --include='*.js' --include='*.jsx' \
    --include='*.mjs' --include='*.cjs' --include='*.py' --include='*.go' \
    --include='*.rb' --include='*.java' --include='*.kt' --include='*.swift' \
    --include='*.php' --include='*.cs' --include='*.rs' --include='*.sh' \
    --exclude-dir=node_modules --exclude-dir=.git --exclude-dir=dist \
    --exclude-dir=build --exclude-dir=vendor \
    "${TAG_PATTERN}" . 2>/dev/null | sed 's|^\./||' | sort
)

if [[ ${#tagged_files[@]} -eq 0 ]]; then
  echo "No PII-tagged source files found. Nothing to check."
  exit 0
fi

# Parse CODEOWNERS into pattern -> owners mappings.
# Lines starting with # are comments; blank lines ignored.
# Format: <pattern> <owner1> [owner2 ...]
patterns=()
owners_list=()

while IFS= read -r line; do
  # Strip leading/trailing whitespace.
  line="$(echo "${line}" | sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//')"
  [[ -z "${line}" ]] && continue
  [[ "${line}" == \#* ]] && continue

  # Split into pattern and owners.
  pattern="$(echo "${line}" | awk '{print $1}')"
  owners="$(echo "${line}" | awk '{$1=""; sub(/^[[:space:]]+/, ""); print}')"
  [[ -z "${pattern}" || -z "${owners}" ]] && continue

  patterns+=("${pattern}")
  owners_list+=("${owners}")
done < "${CODEOWNERS_FILE}"

# Convert a CODEOWNERS pattern to a regex matching repo-relative paths.
pattern_to_regex() {
  local pat="$1"
  # Normalize: strip leading slash.
  pat="${pat#/}"

  # If pattern has no slash, it matches at any depth (basename match).
  local anchored=""
  if [[ "${pat}" != */* ]]; then
    anchored="(^|/)"
  else
    anchored="^"
  fi

  # Escape regex metacharacters except * and ?.
  local escaped
  escaped="$(printf '%s' "${pat}" | sed -e 's/[.[\^$()+{}|]/\\&/g')"

  # Convert glob wildcards to regex.
  # ** matches across directories; * matches within a segment; ? matches one char.
  escaped="$(printf '%s' "${escaped}" | sed -e 's/\*\*/__DOUBLESTAR__/g')"
  escaped="$(printf '%s' "${escaped}" | sed -e 's/\*/[^/]*/g')"
  escaped="$(printf '%s' "${escaped}" | sed -e 's/__DOUBLESTAR__/.*/g')"
  escaped="$(printf '%s' "${escaped}" | sed -e 's/?/[^/]/g')"

  # If pattern ends with a slash, it matches everything under that directory.
  if [[ "${pat}" == */ ]]; then
    escaped="${escaped}.*"
  fi

  printf '%s%s$' "${anchored}" "${escaped}"
}

# Find the last matching CODEOWNERS entry for a given file path.
# CODEOWNERS uses last-match-wins semantics.
find_owners_for_file() {
  local file="$1"
  local matched_owners=""
  local i
  for ((i = 0; i < ${#patterns[@]}; i++)); do
    local regex
    regex="$(pattern_to_regex "${patterns[$i]}")"
    if printf '%s' "${file}" | grep -qE "${regex}"; then
      matched_owners="${owners_list[$i]}"
    fi
  done
  printf '%s' "${matched_owners}"
}

missing=0
for file in "${tagged_files[@]}"; do
  owners="$(find_owners_for_file "${file}")"
  if [[ -z "${owners}" ]]; then
    echo "ERROR: PII-tagged file lacks CODEOWNERS reviewer: ${file}" >&2
    missing=$((missing + 1))
  else
    echo "OK: ${file} -> ${owners}"
  fi
done

if [[ ${missing} -gt 0 ]]; then
  echo "" >&2
  echo "FAILED: ${missing} PII-tagged file(s) have no matching reviewer in .github/CODEOWNERS." >&2
  echo "Add a CODEOWNERS entry covering each file listed above." >&2
  exit 1
fi

echo ""
echo "All ${#tagged_files[@]} PII-tagged file(s) have CODEOWNERS coverage."
exit 0