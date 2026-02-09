#!/usr/bin/env bash
set -euo pipefail

echo "=== Tearing down Kind cluster ==="

if kind get clusters 2>/dev/null | grep -q "^kind$"; then
  kind delete cluster
  echo "Kind cluster deleted."
else
  echo "No Kind cluster found."
fi
