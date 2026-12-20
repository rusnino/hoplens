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
# The r1 ── r2 link has an MTU of 1400 (path MTU tests); the others 1500.
#
# Load balancing (Paris / multipath tests): the server also has 10.99.6.1
# (fd99:6::1), reached through r2 or through a second router r2b:
#
#   hl-r1 10.99.4.1 ── 10.99.4.2 hl-r2b 10.99.5.1 ── 10.99.5.2 hl-server
#         fd99:4::1 ── fd99:4::2        fd99:5::1 ── fd99:5::2
#
# r1 picks the path per flow with nftables, by the ICMP checksum, like routers
# that hash the first 4 bytes of the transport header (Linux's own multipath
# hash ignores ICMP fields, so plain ECMP routes would not spread the probes);
# UDP probes by their source port.
#
# Scans (hoplens-scan): r1 also holds 10.99.1.20 on the client's subnet, which
# ignores ping but resets TCP connections, like a device that filters ICMP;
# the server drops TCP port 81 (a filtered port).
#
# PMTU black hole: the server also has 10.99.7.1 (fd99:7::1), reached through
# r2, whose forward filter drops packets over 1200 bytes to it without any
# ICMP report. r2 checks the TTL before that filter, so a TTL-limited probe
# still gets Time Exceeded from r2: large packets reach r2 and vanish after.
#
# Jumbo LAN (path MTU): hl-client 10.99.8.2 (MTU 9000) ── bridge hl-sw ──
# hl-big 10.99.8.1 (MTU 9000) and hl-small 10.99.8.3 behind a 1500 port.
# With IPv6: fd99:8::2, fd99:8::ff:fe00:801 (the same interface identifier as
# the big host's link-local address) and fd99:8::3, for the IPv6 neighbours.
#
# Names (resolve_with tests): `ip netns exec` puts /etc/netns/hl-client/hosts
# over /etc/hosts, where hl-server has both addresses and hl-server4 only
# IPv4.
#
# Usage (root):  netns-topology.sh up | down
# Then run tests inside the client namespace, e.g.:
#   ip netns exec hl-client env HOPLENS_NETNS=1 cargo test -p hoplens-probe --test netns
set -euo pipefail

ns() { ip netns exec "$1" "${@:2}"; }

down() {
  for n in hl-client hl-r1 hl-r2 hl-r2b hl-server hl-sw hl-big hl-small; do
    ip netns del "$n" 2>/dev/null || true
  done
  rm -rf /etc/netns/hl-client
}

up() {
  down
  for n in hl-client hl-r1 hl-r2 hl-r2b hl-server hl-sw hl-big hl-small; do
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
  mkdir -p /etc/netns/hl-client
  cat >/etc/netns/hl-client/hosts <<'HOSTS'
127.0.0.1 localhost
::1 localhost
10.99.3.2 hl-server hl-server4
fd99:3::2 hl-server
10.99.8.3 hl-small.lan
fd99:8::3 hl-small.lan
HOSTS

  ip link add c0 netns hl-client type veth peer name r1a netns hl-r1
  ip link add r1b netns hl-r1 type veth peer name r2a netns hl-r2
  ip link add r2b netns hl-r2 type veth peer name s0 netns hl-server
  ip link add r1c netns hl-r1 type veth peer name r3a netns hl-r2b
  ip link add r3b netns hl-r2b type veth peer name s1 netns hl-server

  ns hl-client ip addr add 10.99.1.2/24 dev c0
  ns hl-r1 ip addr add 10.99.1.1/24 dev r1a
  ns hl-r1 ip addr add 10.99.2.1/24 dev r1b
  ns hl-r2 ip addr add 10.99.2.2/24 dev r2a
  ns hl-r2 ip addr add 10.99.3.1/24 dev r2b
  ns hl-server ip addr add 10.99.3.2/24 dev s0
  ns hl-r1 ip addr add 10.99.4.1/24 dev r1c
  ns hl-r2b ip addr add 10.99.4.2/24 dev r3a
  ns hl-r2b ip addr add 10.99.5.1/24 dev r3b
  ns hl-server ip addr add 10.99.5.2/24 dev s1
  ns hl-server ip addr add 10.99.6.1/32 dev lo
  ns hl-server ip addr add 10.99.7.1/32 dev lo
  # Probes arrive through r2b but the server answers through r2: no reverse
  # path filter (Ubuntu's loose mode would pass too, strict mode would not).
  ns hl-server sysctl -qw net.ipv4.conf.all.rp_filter=0 net.ipv4.conf.s1.rp_filter=0

  ns hl-r1 ip link set r1b mtu 1400
  ns hl-r2 ip link set r2a mtu 1400

  ns hl-client ip link set c0 up
  ns hl-r1 ip link set r1a up
  ns hl-r1 ip link set r1b up
  ns hl-r2 ip link set r2a up
  ns hl-r2 ip link set r2b up
  ns hl-server ip link set s0 up
  ns hl-r1 ip link set r1c up
  ns hl-r2b ip link set r3a up
  ns hl-r2b ip link set r3b up
  ns hl-server ip link set s1 up

  # Jumbo LAN (path MTU): the client's second link (MTU 9000) on a bridge
  # "switch" with a jumbo host and a host whose switch port takes 1500, so
  # the bridge drops larger frames to it without a word.
  ip link add c2 netns hl-client type veth peer name sw0 netns hl-sw
  ip link add sw1 netns hl-sw type veth peer name bg0 netns hl-big
  ip link add sw2 netns hl-sw type veth peer name sm0 netns hl-small
  # A fixed MAC, so the jumbo host's link-local address is a known EUI-64
  # one (fe80::ff:fe00:801) for the IPv6 neighbours test.
  ns hl-big ip link set bg0 address 02:00:00:00:08:01
  ns hl-sw ip link add br0 type bridge
  for p in sw0 sw1 sw2; do ns hl-sw ip link set "$p" master br0; done
  for l in "hl-client c2" "hl-sw sw0" "hl-sw sw1" "hl-big bg0"; do
    set -- $l
    ns "$1" ip link set "$2" mtu 9000
  done
  ns hl-client ip addr add 10.99.8.2/24 dev c2
  ns hl-big ip addr add 10.99.8.1/24 dev bg0
  ns hl-small ip addr add 10.99.8.3/24 dev sm0
  for l in "hl-client c2" "hl-sw sw0" "hl-sw sw1" "hl-sw sw2" "hl-sw br0" \
    "hl-big bg0" "hl-small sm0"; do
    set -- $l
    ns "$1" ip link set "$2" up
  done

  ns hl-client ip route add default via 10.99.1.1
  ns hl-r1 ip route add 10.99.3.0/24 via 10.99.2.2
  ns hl-r2 ip route add default via 10.99.2.1
  ns hl-server ip route add default via 10.99.3.1
  # 10.99.6.1: via r2 by default, via r2b for flows that nftables marks.
  ns hl-r1 ip route add 10.99.6.0/24 via 10.99.2.2
  ns hl-r1 ip route add 10.99.7.0/24 via 10.99.2.2
  ns hl-r1 ip route add 10.99.6.0/24 via 10.99.4.2 table 100
  ns hl-r1 ip rule add fwmark 1 table 100
  ns hl-r2 ip route add 10.99.6.0/24 via 10.99.3.2
  ns hl-r2 ip route add 10.99.7.0/24 via 10.99.3.2
  ns hl-r2b ip route add default via 10.99.4.1
  ns hl-r2b ip route add 10.99.6.0/24 via 10.99.5.2

  for r in hl-r1 hl-r2 hl-r2b; do
    ns "$r" sysctl -qw net.ipv4.ip_forward=1
  done
  # Routers answer every probe, and the server every UDP probe (Port
  # Unreachable is rate-limited like Time Exceeded).
  for r in hl-r1 hl-r2 hl-r2b hl-server; do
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
    a6 hl-r1 fd99:4::1/64 r1c
    a6 hl-r2b fd99:4::2/64 r3a
    a6 hl-r2b fd99:5::1/64 r3b
    a6 hl-server fd99:5::2/64 s1
    # The jumbo LAN: the big host's unique-local address shares its
    # link-local's interface identifier (one device), the small host's not.
    a6 hl-client fd99:8::2/64 c2
    a6 hl-big fd99:8::ff:fe00:801/64 bg0
    a6 hl-small fd99:8::3/64 sm0
    ns hl-server ip -6 addr add fd99:6::1/128 dev lo
    ns hl-server ip -6 addr add fd99:7::1/128 dev lo
    ns hl-client ip -6 route add default via fd99:1::1
    ns hl-r1 ip -6 route add fd99:3::/64 via fd99:2::2
    ns hl-r2 ip -6 route add default via fd99:2::1
    ns hl-server ip -6 route add default via fd99:3::1
    ns hl-r1 ip -6 route add fd99:6::/64 via fd99:2::2
    ns hl-r1 ip -6 route add fd99:7::/64 via fd99:2::2
    ns hl-r1 ip -6 route add fd99:6::/64 via fd99:4::2 table 100
    ns hl-r1 ip -6 rule add fwmark 1 table 100
    ns hl-r2 ip -6 route add fd99:6::/64 via fd99:3::2
    ns hl-r2 ip -6 route add fd99:7::/64 via fd99:3::2
    ns hl-r2b ip -6 route add default via fd99:4::1
    ns hl-r2b ip -6 route add fd99:6::/64 via fd99:5::2
    for r in hl-r1 hl-r2 hl-r2b; do
      ns "$r" sysctl -qw net.ipv6.conf.all.forwarding=1
    done
    for r in hl-r1 hl-r2 hl-r2b hl-server; do
      ns "$r" sysctl -qw net.ipv6.icmp.ratelimit=0
    done
    # Wait until every IPv6 address (link-local included) is usable.
    for _ in $(seq 50); do
      busy=0
      for n in hl-client hl-r1 hl-r2 hl-r2b hl-server hl-big hl-small; do
        [ -z "$(ns "$n" ip -6 addr show tentative)" ] || busy=1
      done
      [ "$busy" = 0 ] && break
      sleep 0.1
    done
  fi

  # Per-flow load balancer on r1 (see the top of this file).
  # UDP flows go by source port (routers hash the five-tuple).
  rules='ip daddr 10.99.6.0/24 ip protocol icmp @th,16,16 & 1 == 1 meta mark set 1
    ip daddr 10.99.6.0/24 udp sport & 1 == 1 meta mark set 1'
  family=ip
  if [ -d /proc/sys/net/ipv6 ]; then
    family=inet
    rules="$rules
    ip6 daddr fd99:6::/64 meta l4proto ipv6-icmp @th,16,16 & 1 == 1 meta mark set 1
    ip6 daddr fd99:6::/64 udp sport & 1 == 1 meta mark set 1"
  fi
  printf 'table %s hl_lb {\n  chain pre {\n    type filter hook prerouting priority mangle; policy accept;\n    %s\n  }\n}\n' \
    "$family" "$rules" | ns hl-r1 nft -f -

  # A quiet device and a filtered port for the scan tests (see the top).
  ns hl-r1 ip addr add 10.99.1.20/24 dev r1a
  printf 'table ip hl_quiet {\n  chain in {\n    type filter hook input priority 0; policy accept;\n    ip daddr 10.99.1.20 icmp type echo-request drop\n  }\n}\n' \
    | ns hl-r1 nft -f -
  printf 'table %s hl_fw {\n  chain in {\n    type filter hook input priority 0; policy accept;\n    tcp dport 81 drop\n  }\n}\n' \
    "$family" | ns hl-server nft -f -

  # PMTU black hole on r2 toward 10.99.7.1 (see the top): forwarded packets
  # over 1200 bytes are dropped silently; r2's own TTL check comes first.
  rules='ip daddr 10.99.7.1 meta length > 1200 drop'
  family=ip
  if [ -d /proc/sys/net/ipv6 ]; then
    family=inet
    rules="$rules
    ip6 daddr fd99:7::1 meta length > 1200 drop"
  fi
  printf 'table %s hl_bh {\n  chain big {\n    type filter hook forward priority 0; policy accept;\n    %s\n  }\n}\n' \
    "$family" "$rules" | ns hl-r2 nft -f -

  # Unprivileged ping sockets for every group, like Android allows apps
  # (the same range also covers ICMPv6 ping sockets).
  ns hl-client sysctl -qw net.ipv4.ping_group_range="0 2147483647"

  # Warm the neighbour caches (ARP, IPv6 ND) on every router link, as on a
  # network that is in use. Otherwise the first probes of a test are the
  # first packets on a link: if that first neighbour solicitation is lost,
  # the kernel asks again only after 1 s, the probe timeout, and one
  # router's whole batch times out (the IPv6 multipath flake,
  # docs/testing.md). One ping per link resolves both ends.
  command -v ping >/dev/null ||
    echo "netns-topology: no ping (iputils-ping); neighbour caches stay cold" >&2
  warm() { ns "$1" ping "${@:2}" -c 1 -W 2 -q >/dev/null 2>&1 || true; }
  warm hl-client 10.99.1.1
  warm hl-r1 10.99.2.2
  warm hl-r1 10.99.4.2
  warm hl-r2 10.99.3.2
  warm hl-r2b 10.99.5.2
  warm hl-client 10.99.8.1
  warm hl-client 10.99.8.3
  if [ -d /proc/sys/net/ipv6 ]; then
    warm hl-client -6 fd99:1::1
    warm hl-r1 -6 fd99:2::2
    warm hl-r1 -6 fd99:4::2
    warm hl-r2 -6 fd99:3::2
    warm hl-r2b -6 fd99:5::2
  fi
}

"${1:?usage: $0 up|down}"
