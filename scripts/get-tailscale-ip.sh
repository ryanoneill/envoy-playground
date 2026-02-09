#!/usr/bin/env bash
set -euo pipefail

# Query Headscale for a node's Tailscale IP address.
# Usage: get-tailscale-ip.sh <hostname>

HOSTNAME="${1:?Usage: get-tailscale-ip.sh <hostname>}"

HEADSCALE_POD=$(kubectl get pods -n headscale -l app=headscale -o jsonpath='{.items[0].metadata.name}')

IP=$(kubectl exec -n headscale "${HEADSCALE_POD}" -- \
  headscale nodes list --output json 2>/dev/null \
  | jq -r ".nodes[] | select(.given_name == \"${HOSTNAME}\") | .ip_addresses[0]")

if [[ -z "${IP}" || "${IP}" == "null" ]]; then
  echo "ERROR: Could not find Tailscale IP for hostname '${HOSTNAME}'" >&2
  exit 1
fi

echo "${IP}"
