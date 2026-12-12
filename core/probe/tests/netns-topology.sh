#!/usr/bin/env bash
# Builds a small routed network in Linux network namespaces so traceroute can
# be tested against real kernel ICMP behaviour, without internet access:
#
#   hl-client 10.99.1.2 ── 10.99.1.1 hl-r1 10.99.2.1 ── 10.99.2.2 hl-r2 10.99.3.1 ── 10.99.3.2 hl-server
#
# and the same path over IPv6 (when the kernel has IPv6):
#
#   fd99:1::2 ── fd99:1::1 r1 fd99:2::1 ── fd99:2::2 r2 fd99:3::1 ── fd99:3::2
#
# Usage (root):  netns-topology.sh up | down
# Then run tests inside the client namespace, e.g.:
#   ip netns exec hl-client env HOPLENS_NETNS=1 cargo test -p hoplens-probe --test netns
set -euo pipefail

ns() { ip netns exec "$1" "${@:2}"; }

down() {
  for n in hl-client hl-r1 hl-r2 hl-server; do
    ip netns del "$n" 2>/dev/null || true
  done
}

up() {
  down
  for n in hl-client hl-r1 hl-r2 hl-server; do
    ip netns add "$n"
    if [ -d /proc/sys/net/ipv6 ]; then
      # No duplicate address detection: link-local addresses stay
      # "tentative" for a second or more, and neighbor discovery (so IPv6
      # forwarding and ICMPv6 errors) stalls until they are usable.
      ns "$n" sysctl -qw net.ipv6.conf.default.accept_dad=0
      ns "$n" sysctl -qw net.ipv6.conf.all.accept_dad=0
    fi
    ns "$n" ip link set lo up
  done

  ip link add c0 netns hl-client type veth peer name r1a netns hl-r1
  ip link add r1b netns hl-r1 type veth peer name r2a netns hl-r2
  ip link add r2b netns hl-r2 type veth peer name s0 netns hl-server

  ns hl-client ip addr add 10.99.1.2/24 dev c0
  ns hl-r1 ip addr add 10.99.1.1/24 dev r1a
  ns hl-r1 ip addr add 10.99.2.1/24 dev r1b
  ns hl-r2 ip addr add 10.99.2.2/24 dev r2a
  ns hl-r2 ip addr add 10.99.3.1/24 dev r2b
  ns hl-server ip addr add 10.99.3.2/24 dev s0

  ns hl-client ip link set c0 up
  ns hl-r1 ip link set r1a up
  ns hl-r1 ip link set r1b up
  ns hl-r2 ip link set r2a up
  ns hl-r2 ip link set r2b up
  ns hl-server ip link set s0 up

  ns hl-client ip route add default via 10.99.1.1
  ns hl-r1 ip route add 10.99.3.0/24 via 10.99.2.2
  ns hl-r2 ip route add default via 10.99.2.1
  ns hl-server ip route add default via 10.99.3.1

  for r in hl-r1 hl-r2; do
    ns "$r" sysctl -qw net.ipv4.ip_forward=1
    ns "$r" sysctl -qw net.ipv4.icmp_ratelimit=0
    # Global ICMP budget (randomised initial credit on newer kernels): raise it
    # so bursts of parallel probes are not dropped. Ignore older kernels where
    # these knobs are not per-namespace.
    ns "$r" sysctl -qw net.ipv4.icmp_msgs_per_sec=100000 2>/dev/null || true
    ns "$r" sysctl -qw net.ipv4.icmp_msgs_burst=100000 2>/dev/null || true
  done
  if [ -d /proc/sys/net/ipv6 ]; then
    a6() { ns "$1" ip -6 addr add "$2" dev "$3" nodad; }
    a6 hl-client fd99:1::2/64 c0
    a6 hl-r1 fd99:1::1/64 r1a
    a6 hl-r1 fd99:2::1/64 r1b
    a6 hl-r2 fd99:2::2/64 r2a
    a6 hl-r2 fd99:3::1/64 r2b
    a6 hl-server fd99:3::2/64 s0
    ns hl-client ip -6 route add default via fd99:1::1
    ns hl-r1 ip -6 route add fd99:3::/64 via fd99:2::2
    ns hl-r2 ip -6 route add default via fd99:2::1
    ns hl-server ip -6 route add default via fd99:3::1
    for r in hl-r1 hl-r2; do
      ns "$r" sysctl -qw net.ipv6.conf.all.forwarding=1
      ns "$r" sysctl -qw net.ipv6.icmp.ratelimit=0
    done
    # Wait until every IPv6 address (link-local included) is usable.
    for _ in $(seq 50); do
      busy=0
      for n in hl-client hl-r1 hl-r2 hl-server; do
        [ -z "$(ns "$n" ip -6 addr show tentative)" ] || busy=1
      done
      [ "$busy" = 0 ] && break
      sleep 0.1
    done
  fi

  # Unprivileged ping sockets for every group, like Android allows apps
  # (the same range also covers ICMPv6 ping sockets).
  ns hl-client sysctl -qw net.ipv4.ping_group_range="0 2147483647"
}

"${1:?usage: $0 up|down}"
