# Adaptive Admission Controller

An Envoy dynamic module (Rust) that monitors system health metrics on a background thread and sheds load when the system is under stress. It protects a WireGuard tunnel from being overwhelmed by rejecting new connections before they consume tunnel capacity.

## System Architecture

The admission controller runs on both sides of a WireGuard tunnel, each using the appropriate Envoy filter type:

```mermaid
graph LR
    subgraph client ["Client Pod"]
        curl["curl"]
        subgraph envoy_client ["Envoy :10000"]
            nf["Network Filter<br/><i>admission_controller</i>"]
            tcp["tcp_proxy"]
        end
        subgraph bg_client ["Background Thread"]
            poll_c["Metric Poller<br/><i>250ms interval</i>"]
            health_c[("SystemHealth<br/>(atomics)")]
        end
        ts_client["Tailscale<br/>tailscale0"]
    end

    subgraph gateway ["Gateway Pod"]
        subgraph envoy_gw ["Envoy :3128"]
            hf["HTTP Filter<br/><i>admission_controller</i>"]
            dfp["dynamic_forward_proxy"]
        end
        subgraph bg_gw ["Background Thread"]
            poll_g["Metric Poller<br/><i>250ms interval</i>"]
            health_g[("SystemHealth<br/>(atomics)")]
        end
        ts_gw["Tailscale<br/>tailscale0"]
    end

    nginx["nginx"]

    curl --> nf
    nf -- "admit" --> tcp
    nf -. "reject:<br/>close TCP" .-> curl
    tcp --> ts_client
    ts_client -- "WireGuard<br/>tunnel" --> ts_gw
    ts_gw --> hf
    hf -- "admit" --> dfp
    hf -. "reject:<br/>503" .-> ts_gw
    dfp --> nginx

    poll_c -- "read" --> health_c
    health_c -- "should_reject?" --> nf
    poll_g -- "read" --> health_g
    health_g -- "should_reject?" --> hf

    style nf fill:#f96,stroke:#333
    style hf fill:#f96,stroke:#333
    style health_c fill:#69f,stroke:#333
    style health_g fill:#69f,stroke:#333
```

**Client-side (network filter):** Rejects at the TCP layer before any HTTP parsing. New connections are closed with `NoFlush` before reaching `tcp_proxy`. This is the first line of defense — it prevents overloaded traffic from even entering the WireGuard tunnel.

**Server-side (HTTP filter):** Rejects CONNECT requests with `503 Service Unavailable` before they reach `dynamic_forward_proxy`. This protects the gateway if it is independently overloaded.

Both filters are compiled into a single `.so` and registered via `declare_all_init_functions!`.

## Metrics

The background thread polls these metrics and computes deltas between samples:

| Metric | Source | Signal |
|--------|--------|--------|
| CPU utilization | `/proc/stat` (delta) | Overall compute pressure |
| tx_dropped | `/sys/class/net/tailscale0/statistics/tx_dropped` | WireGuard staged queue overflow (128-pkt limit) |
| tx_errors | `/sys/class/net/tailscale0/statistics/tx_errors` | Tunnel routing failures |
| rx_errors | `/sys/class/net/tailscale0/statistics/rx_errors` | Decryption/validation failures |
| UDP RcvbufErrors | `/proc/net/snmp` | Receive socket buffer overflow |
| UDP SndbufErrors | `/proc/net/snmp` | Send socket buffer overflow |

WireGuard has no retransmit counters (it is a stateless UDP tunnel). `tx_dropped` is the closest signal to "the tunnel can't keep up" — it fires when the 128-packet staged queue overflows.

All file paths are accessible from the Envoy container because pods share a network namespace with their Tailscale sidecar.

## Admission Algorithm

The controller uses a threshold-with-hysteresis algorithm to prevent oscillation:

```mermaid
stateDiagram-v2
    [*] --> Admitting

    Admitting --> Rejecting : ANY metric exceeds threshold
    Rejecting --> Rejecting : ANY metric exceeds threshold<br/>(reset recovery counter)
    Rejecting --> Recovering : ALL metrics healthy<br/>(increment counter)
    Recovering --> Rejecting : ANY metric exceeds threshold<br/>(reset recovery counter)
    Recovering --> Admitting : counter >= recovery_intervals
```

On each poll interval:

1. Sample CPU, WireGuard stats, and UDP stats
2. Compute deltas from the previous sample
3. If **any** threshold is exceeded: set `rejecting = true`, reset recovery counter to 0
4. If **all** metrics are healthy: increment recovery counter
5. If recovery counter reaches `recovery_intervals`: set `rejecting = false`

The hysteresis prevents flapping: after an overload event, the system must be healthy for N consecutive intervals before traffic is re-admitted.

## Threading Model

```mermaid
graph TB
    subgraph main_thread ["Envoy Main Thread"]
        init["init()"]
        config["FilterConfig::new()"]
        bg_start["BackgroundService::start()"]
    end

    subgraph bg_thread ["Dedicated OS Thread"]
        rt["Tokio Runtime"]
        loop["Poll Loop<br/>(tokio::select!)"]
        samplers["CpuSampler<br/>WireguardSampler<br/>UdpSampler"]
    end

    subgraph workers ["Envoy Worker Threads"]
        w1["Worker 1<br/>NetworkFilter"]
        w2["Worker 2<br/>NetworkFilter"]
        wn["Worker N<br/>NetworkFilter"]
    end

    shared[("Arc&lt;SystemHealth&gt;<br/>AtomicBool + AtomicU32")]

    init --> config
    config --> bg_start
    bg_start --> rt
    rt --> loop
    loop --> samplers
    samplers -- "update()" --> shared
    shared -- "should_reject()" --> w1
    shared -- "should_reject()" --> w2
    shared -- "should_reject()" --> wn

    style shared fill:#69f,stroke:#333
```

- `FilterConfig` is created on Envoy's main thread and must be `Sync` (shared across workers via `&self`)
- `Filter` instances are per-connection/per-request, thread-local to worker threads (no `Sync` required)
- `SystemHealth` uses `AtomicBool` and `AtomicU32` — no locks on the hot path
- The `BackgroundService` wraps its shutdown channel in `Mutex<Option<Sender>>` to satisfy `Sync` at the type level without `unsafe`. The Mutex is only locked once during `Drop`.

## Configuration

The filter config is passed as JSON via `google.protobuf.StringValue`:

```json
{
  "interface_name": "tailscale0",
  "cpu_threshold": 0.90,
  "tx_dropped_threshold": 1,
  "tx_errors_threshold": 1,
  "rx_errors_threshold": 1,
  "udp_rcvbuf_errors_threshold": 1,
  "udp_sndbuf_errors_threshold": 1,
  "poll_interval_ms": 1000,
  "recovery_intervals": 3
}
```

All fields have defaults. An empty config uses `tailscale0` with a 90% CPU threshold and 1-second polling.

| Field | Default | Description |
|-------|---------|-------------|
| `interface_name` | `tailscale0` | Network interface to monitor in sysfs |
| `cpu_threshold` | `0.90` | CPU utilization fraction that triggers rejection |
| `tx_dropped_threshold` | `1` | tx_dropped delta per interval that triggers rejection |
| `tx_errors_threshold` | `1` | tx_errors delta per interval that triggers rejection |
| `rx_errors_threshold` | `1` | rx_errors delta per interval that triggers rejection |
| `udp_rcvbuf_errors_threshold` | `1` | UDP receive buffer errors delta per interval |
| `udp_sndbuf_errors_threshold` | `1` | UDP send buffer errors delta per interval |
| `poll_interval_ms` | `1000` | How often to sample metrics (milliseconds) |
| `recovery_intervals` | `3` | Consecutive healthy intervals required before re-admitting |

## Load Test Results

With the CPU threshold lowered to 30% and 500 requests at 50 concurrency through the WireGuard tunnel:

```
$ kubectl exec client -c curl -- sh -c '
    seq 1 500 | xargs -P50 -I{} sh -c "
      curl -s -o /dev/null -w \"%{http_code}\" --connect-timeout 3 --max-time 5 \
        --proxy http://localhost:10000 --proxytunnel \
        http://destination.server-side.svc.cluster.local/"'

    304 SUCCESS     (61% — admitted before CPU spike)
    196 REJECTED    (39% — closed by network filter)
```

The first wave of requests passed through while CPU was below threshold. As the flood drove CPU above 30%, the background poller detected overload and the network filter began closing new TCP connections. Once the burst subsided and CPU dropped below 30% for enough consecutive intervals, the controller recovered and resumed admitting traffic.

## Building

```bash
# Run tests (44 unit tests)
make test

# Build the shared library
make build

# Build the Docker image (Envoy v1.37.0 + .so)
make docker-build
```

## Project Structure

```
admission-controller/
  src/
    lib.rs                  # Filter registration via declare_all_init_functions!
    config.rs               # AdmissionConfig (serde, defaults, validation)
    decision.rs             # SystemHealth (atomics), evaluate_overload()
    background.rs           # OS thread + tokio runtime, metric polling loop
    network_filter.rs       # Client-side: reject TCP on overload
    http_filter.rs          # Server-side: reject CONNECT with 503 on overload
    metrics/
      mod.rs                # MetricSnapshot, MetricError
      cpu.rs                # CpuSampler: /proc/stat delta-based utilization
      wireguard.rs          # WireguardSampler: sysfs interface statistics
      udp.rs                # UdpSampler: /proc/net/snmp UDP error counters
```
