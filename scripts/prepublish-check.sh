#!/usr/bin/env bash
# Pre-publish check for RustAlgo.
#
# Scans every file in the git index (what the next commit would publish) and
# refuses private research notes, databases, environment files, keys, files
# larger than 5 MB, local absolute paths and likely secrets.
#
# Usage:
#   scripts/prepublish-check.sh            report problems, exit 1 if any
#   scripts/prepublish-check.sh --unstage  hold back offending changes: the index
#                                          entry goes back to the last commit (a new
#                                          file is dropped from the index); working
#                                          copies are kept, exit 0
set -u

unstage=0
if [ "${1:-}" = "--unstage" ]; then
  unstage=1
fi

root=$(git rev-parse --show-toplevel) || exit 2
cd "$root" || exit 2

report=$(mktemp)
trap 'rm -f "$report"' EXIT

flag() {
  printf '%s\t%s\n' "$1" "$2" >> "$report"
}

# Path and size rules.
while IFS= read -r f; do
  [ -z "$f" ] && continue
  case "$f" in
    docs/openalgo-notes/*) flag "$f" "private research notes" ;;
    *.db|*.db-wal|*.db-shm|*.sqlite|*.sqlite3) flag "$f" "database file" ;;
    .env|.env.*|*/.env|*/.env.*) flag "$f" "environment file" ;;
    *.pem|*.key|*.p12|*.pfx) flag "$f" "key or certificate file" ;;
  esac
  size=$(git cat-file -s ":$f" 2>/dev/null || echo 0)
  if [ "$size" -gt 5242880 ]; then
    flag "$f" "larger than 5 MB"
  fi
done < <(git ls-files --cached)

# Content rules, applied to the indexed (staged) version of text files.
# A Windows drive-absolute path (a drive letter, a colon, then a slash or
# backslash) reveals the layout of the local machine. A drive letter right after
# a slash is a file:/// URL used in tests and is allowed.
git grep --cached -lIE '(^|[^A-Za-z0-9_/])[A-Za-z]:[\\/]' 2>/dev/null |
  while IFS= read -r f; do flag "$f" "local absolute path"; done

# Git Bash and WSL forms of the same paths.
git grep --cached -lIE '(^|[^A-Za-z0-9_.])/(mnt/)?[a-z]/Users/' 2>/dev/null |
  while IFS= read -r f; do flag "$f" "local absolute path"; done

git grep --cached -lIiE '(api_secret|apisecret|access_token|accesstoken)[[:space:]]*[:=][[:space:]]*["'"'"'][A-Za-z0-9]{16,}["'"'"']' 2>/dev/null |
  while IFS= read -r f; do flag "$f" "possible secret value"; done

git grep --cached -lIE '(ghp_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,}|-----BEGIN [A-Z ]*PRIVATE KEY-----)' 2>/dev/null |
  while IFS= read -r f; do flag "$f" "token or private key"; done

if [ ! -s "$report" ]; then
  echo "prepublish-check: OK ($(git ls-files --cached | wc -l | tr -d ' ') files checked)"
  exit 0
fi

echo "prepublish-check: problems found"
sort -u "$report" | while IFS="$(printf '\t')" read -r f reason; do
  echo "  $f: $reason"
done

if [ "$unstage" -eq 1 ]; then
  cut -f1 "$report" | sort -u | while IFS= read -r f; do
    git reset -q -- "$f"
  done
  echo "prepublish-check: offending changes held back from the index (working copies kept)"
  exit 0
fi

exit 1
