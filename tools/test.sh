#!/bin/bash
# Runs every test, with up to 4 test programs side by side (TEST_JOBS to change). Prints failures and a total.
# Usage: tools/test.sh [cargo options, for example -p mf-core; default --workspace]
set -uo pipefail
cd "$(dirname "$0")/.."
[ $# -gt 0 ] || set -- --workspace
out=$(mktemp -d); trap 'rm -rf "$out"' EXIT
cargo test "$@" --no-run --message-format=json 2>"$out/build" >"$out/json" || { grep -vE '^ *(Compiling|Fresh)' "$out/build"; grep -o '"rendered":"error[^}]*' "$out/json" | head -20; exit 1; }
# Each test program runs from its own package folder, as cargo does.
python3 - "$out/json" >"$out/list" <<'PY'
import json, os, sys
for line in open(sys.argv[1]):
    m = json.loads(line)
    if m.get("executable") and m.get("profile", {}).get("test"):
        print(os.path.dirname(m["manifest_path"]) + "\t" + m["executable"])
PY
export out
tr '\t\n' '\0\0' <"$out/list" | xargs -0 -n 2 -P "${TEST_JOBS:-4}" bash -c 'cd "$0" && name=$(basename "$1") && { "$1" >"$out/$name.log" 2>&1 || echo "$name" >>"$out/failed"; }'
grep -H "finished in" "$out"/*.log | sed -E 's/.*\/(.*)-[0-9a-f]+\.log.*finished in ([0-9.]+)s/\2 s \1/' | sort -rn | head -5
cat "$out"/*.log | awk '/^test result/ {p += $4; f += $6; i += $8} END {print "passed " p ", failed " f ", ignored " i}'
if [ -s "$out/failed" ]; then while read -r n; do echo "== $n"; tail -40 "$out/$n.log"; done <"$out/failed"; exit 1; fi
