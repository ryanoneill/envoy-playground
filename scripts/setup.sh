#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

echo "=== Phase 0: Build admission controller image ==="
echo "Building admission-controller Docker image..."
docker build -t admission-controller:latest "${ROOT_DIR}/admission-controller"
echo "Admission controller image built."

echo ""
echo "=== Phase 1: Create Kind cluster ==="
if kind get clusters 2>/dev/null | grep -q "^kind$"; then
  echo "Kind cluster already exists, skipping creation."
else
  kind create cluster --config "${ROOT_DIR}/kind/cluster.yaml"
fi
kubectl cluster-info

echo ""
echo "Loading admission-controller image into Kind cluster..."
kind load docker-image admission-controller:latest
echo "Image loaded."

echo ""
echo "=== Phase 2: Deploy Headscale ==="
kubectl apply -f "${ROOT_DIR}/headscale/namespace.yaml"
kubectl apply -f "${ROOT_DIR}/headscale/configmap.yaml"
kubectl apply -f "${ROOT_DIR}/headscale/deployment.yaml"
"${SCRIPT_DIR}/wait-for-ready.sh" headscale headscale

echo ""
echo "=== Phase 3: Create Headscale user and pre-auth keys ==="
HEADSCALE_POD=$(kubectl get pods -n headscale -l app=headscale -o jsonpath='{.items[0].metadata.name}')

kubectl exec -n headscale "${HEADSCALE_POD}" -- \
  headscale users create playground 2>/dev/null || echo "User 'playground' may already exist."

SERVER_KEY=$(kubectl exec -n headscale "${HEADSCALE_POD}" -- \
  headscale preauthkeys create --user playground --reusable --expiration 1h 2>/dev/null)
echo "Server pre-auth key created."

CLIENT_KEY=$(kubectl exec -n headscale "${HEADSCALE_POD}" -- \
  headscale preauthkeys create --user playground --reusable --expiration 1h 2>/dev/null)
echo "Client pre-auth key created."

echo ""
echo "Removing stale Headscale node registrations..."
for NODE_NAME in gateway client; do
  NODE_IDS=$(kubectl exec -n headscale "${HEADSCALE_POD}" -- \
    headscale nodes list --output json 2>/dev/null \
    | jq -r ".[] | select(.name == \"${NODE_NAME}\") | .id") || true
  for NODE_ID in ${NODE_IDS}; do
    kubectl exec -n headscale "${HEADSCALE_POD}" -- \
      headscale nodes delete -i "${NODE_ID}" --force 2>/dev/null || true
    echo "  Deleted stale node: ${NODE_NAME} (id=${NODE_ID})"
  done
done

echo ""
echo "=== Phase 4: Deploy server-side (destination + gateway) ==="
kubectl apply -f "${ROOT_DIR}/server-side/namespace.yaml"
kubectl apply -f "${ROOT_DIR}/server-side/destination.yaml"
kubectl apply -f "${ROOT_DIR}/server-side/envoy-config.yaml"

kubectl create secret generic tailscale-auth \
  --namespace server-side \
  --from-literal=server-auth-key="${SERVER_KEY}" \
  --dry-run=client -o yaml | kubectl apply -f -

kubectl apply -f "${ROOT_DIR}/server-side/gateway.yaml"
"${SCRIPT_DIR}/wait-for-ready.sh" server-side destination

echo "Waiting for gateway pod to be running..."
kubectl wait --for=condition=Ready pod/gateway -n server-side --timeout=120s

echo ""
echo "=== Phase 5: Wait for gateway Tailscale registration ==="
echo "Polling Headscale for gateway node..."
GATEWAY_IP=""
for i in $(seq 1 60); do
  GATEWAY_IP=$("${SCRIPT_DIR}/get-tailscale-ip.sh" gateway 2>/dev/null) && break
  echo "  Attempt ${i}/60: gateway not yet registered, waiting 5s..."
  sleep 5
done

if [[ -z "${GATEWAY_IP}" ]]; then
  echo "ERROR: Gateway did not register with Headscale within timeout." >&2
  exit 1
fi
echo "Gateway Tailscale IP: ${GATEWAY_IP}"

echo ""
echo "=== Phase 6: Deploy client-side ==="
kubectl apply -f "${ROOT_DIR}/client-side/namespace.yaml"

sed "s/__GATEWAY_TAILSCALE_IP__/${GATEWAY_IP}/g" \
  "${ROOT_DIR}/client-side/envoy-config-template.yaml" \
  | kubectl apply -f -

kubectl create secret generic tailscale-auth \
  --namespace client-side \
  --from-literal=client-auth-key="${CLIENT_KEY}" \
  --dry-run=client -o yaml | kubectl apply -f -

kubectl apply -f "${ROOT_DIR}/client-side/client.yaml"

echo "Waiting for client pod to be running..."
kubectl wait --for=condition=Ready pod/client -n client-side --timeout=120s

echo ""
echo "=== Phase 7: Wait for client Tailscale registration ==="
echo "Polling Headscale for client node..."
for i in $(seq 1 60); do
  CLIENT_IP=$("${SCRIPT_DIR}/get-tailscale-ip.sh" client 2>/dev/null) && break
  echo "  Attempt ${i}/60: client not yet registered, waiting 5s..."
  sleep 5
done

if [[ -z "${CLIENT_IP:-}" ]]; then
  echo "ERROR: Client did not register with Headscale within timeout." >&2
  exit 1
fi
echo "Client Tailscale IP: ${CLIENT_IP}"

echo ""
echo "=== Setup Complete ==="
echo "Gateway Tailscale IP: ${GATEWAY_IP}"
echo "Client Tailscale IP:  ${CLIENT_IP}"
echo ""
echo "Run 'scripts/test.sh' to verify the deployment."
