#!/usr/bin/env bash
set -euo pipefail

# Wait for a Kubernetes deployment to become ready.
# Usage: wait-for-ready.sh <namespace> <deployment-name> [timeout-seconds]

NAMESPACE="${1:?Usage: wait-for-ready.sh <namespace> <deployment-name> [timeout-seconds]}"
DEPLOYMENT="${2:?Usage: wait-for-ready.sh <namespace> <deployment-name> [timeout-seconds]}"
TIMEOUT="${3:-120}"

echo "Waiting for deployment ${DEPLOYMENT} in namespace ${NAMESPACE} (timeout: ${TIMEOUT}s)..."

kubectl rollout status deployment/"${DEPLOYMENT}" \
  --namespace "${NAMESPACE}" \
  --timeout="${TIMEOUT}s"

echo "Deployment ${DEPLOYMENT} is ready."
