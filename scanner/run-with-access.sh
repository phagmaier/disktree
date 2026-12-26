#!/usr/bin/env bash
set -euo pipefail
scanner=$(cd "$(dirname "$0")/.." && pwd)/target/release/disktree-scan
only=-all,+dac_read_search
exec sudo -n setpriv --reuid="$(id -u)" --regid="$(id -g)" --init-groups \
  --inh-caps="$only" --ambient-caps="$only" --bounding-set="$only" "$scanner"
