/// An error in plain words and what to try next (UX review §5.5). Screens
/// show [message], then [next]; the original text stays below as a detail
/// for whoever wants it.
typedef Explained = ({String message, String? next});

/// Reads the errors people actually hit. Texts the core already words for
/// people (no route, Local Network off) and unknown ones pass through.
Explained explainError(String raw) {
  final l = raw.toLowerCase();
  bool has(String s) => l.contains(s);

  if (has('local network access is off') ||
      has('has no ipv4 route') ||
      has('has no ipv6 route')) {
    return (message: raw, next: null);
  }
  if (has('cannot resolve') ||
      has('has no address') ||
      has('nodename nor servname') ||
      has('no address associated') ||
      has('name or service not known') ||
      has('failed to lookup address')) {
    return (
      message: 'This host name was not found.',
      next:
          'Check the spelling, or use the IP address. If no name works at '
          'all, this network’s DNS is failing: Network info shows the '
          'connection.',
    );
  }
  if (has('icmp') &&
      (has('permission denied') ||
          has('operation not permitted') ||
          has('os error 13') ||
          has('os error 1)'))) {
    return (
      message: 'This phone does not let apps send ping packets.',
      next:
          'Ping, traceroute, path MTU and the monitor need them. Lookups, '
          'scans and bandwidth tests still work.',
    );
  }
  if (has('network is unreachable') || has('no route to host')) {
    return (
      message: 'There is no route to this address from here.',
      next:
          'Check that the phone is online. On an IPv6-only mobile network, '
          'use a host name rather than an IPv4 address.',
    );
  }
  if (has(':43') && (has('timeout') || has('timed out') || has('refused'))) {
    return (
      message: 'The WHOIS server did not answer.',
      next:
          'Mobile and office networks often block WHOIS (TCP port 43). Try '
          'another network, or the registry’s website.',
    );
  }
  if (has(':53') && (has('timeout') || has('timed out'))) {
    return (
      message: 'The DNS server did not answer.',
      next:
          'Some networks block public DNS servers such as 1.1.1.1 and '
          '8.8.8.8. Ask this network’s own DNS server instead (DNS server → '
          'This network), or try another network.',
    );
  }
  if (has('no answer (timeout)') || has('timed out')) {
    return (
      message: 'No answer in time.',
      next: 'The host may be down, or the network may block this service.',
    );
  }
  if (has('connection refused')) {
    return (
      message: 'The host refused the connection.',
      next: 'Nothing is listening on that port, or a firewall turns it away.',
    );
  }
  if (has('invalid name') || has('not an ip address')) {
    return (
      message: 'That is not a host name or an IP address.',
      next: 'Enter something like example.com, 192.0.2.1 or 2001:db8::1.',
    );
  }
  return (message: raw, next: null);
}
