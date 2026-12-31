#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ -x /tmp/sota-venv/bin/python ]]; then
  export PATH="/tmp/sota-venv/bin:$PATH"
fi
if ! command -v cmake >/dev/null; then
  export PATH="$(python3 -m site --user-base)/bin:$PATH"
fi
if [[ -d .github/workflows ]] && [[ -n "$(find .github/workflows \( -name '*.yml' -o -name '*.yaml' \) -print)" ]]; then
  echo 'Hosted CI is disallowed' >&2
  exit 1
fi
if git ls-files | grep -E '(^|/)(\.status|\.prompt\.txt|\.runner\.sh|\.run\.log|\.events\.jsonl|\.last\.md|[^/]*\.(DONE|dta|log)|target/.*|__pycache__/.*)$|^\.github/workflows/.*\.ya?ml$'; then
  echo 'Unexpected tracked artifact' >&2
  exit 1
fi
export RUSTFLAGS="${RUSTFLAGS:-} -C target-cpu=native"
cargo fmt --all --check
mkdir -p target
cargo build --release --locked --message-format=json-render-diagnostics > target/build.json
cargo test --release --locked
highs=$(python3 - <<'PYTHON'
import json
from pathlib import Path
for line in Path("target/build.json").read_text().splitlines():
    event = json.loads(line)
    if event["reason"] == "build-script-executed" and "highs-sys" in event["package_id"]:
        print(Path(event["out_dir"]) / "lib" / "libhighs.a")
        break
else:
    raise SystemExit("Cargo did not report the HiGHS build directory")
PYTHON
)
cpu=-mcpu=native
runtime=-lc++
if [[ $(uname -m) == x86_64 ]]; then cpu=-march=native; fi
if [[ $(uname) != Darwin ]]; then runtime=-lstdc++; fi
clang -O3 "$cpu" -std=c11 -Wall -Wextra -Werror -pthread -I"${highs%/lib/*}/include/highs" \
  benchmarks/reference.c "$highs" "$runtime" -lm -o target/reference
export FTR_CPU_FLAG="$cpu"
unset PYTHONOPTIMIZE
python3 benchmarks/check.py "$@"
