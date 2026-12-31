#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
if ! command -v cmake >/dev/null; then
  export PATH="$(python3 -m site --user-base)/bin:$PATH"
fi
if [[ -d .github/workflows ]] && [[ -n "$(find .github/workflows \( -name '*.yml' -o -name '*.yaml' \) -print)" ]]; then
  echo 'Hosted CI is disallowed' >&2
  exit 1
fi
if git rev-parse --git-dir >/dev/null 2>&1 && git ls-files | grep -E '(^|/)(\.status|\.prompt\.txt|\.runner\.sh|\.run\.log|\.events\.jsonl|\.last\.md|[^/]*\.DONE)$|^\.github/workflows/.*\.ya?ml$'; then
  echo 'Unexpected tracked artifact' >&2
  exit 1
fi
cargo fmt --all --check
cargo build --release --locked
cargo test --release --locked
clang -O3 -std=c11 -Wall -Wextra -Werror benchmarks/reference.c -o target/reference
python3 benchmarks/check.py
