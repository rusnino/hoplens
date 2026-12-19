import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/subnet/subnet.dart';

void main() {
  test('an IPv4 /24', () {
    final s = Subnet.parse('192.168.1.10/24');
    expect(s.cidr, '192.168.1.0/24');
    expect(s.format(s.mask), '255.255.255.0');
    expect(s.format(s.last), '192.168.1.255');
    final (first, last, count) = s.hosts;
    expect([s.format(first), s.format(last)], ['192.168.1.1', '192.168.1.254']);
    expect(count, BigInt.from(254));
    expect(s.size, BigInt.from(256));
    expect(s.kind, 'Private (RFC 1918)');
    expect(s.reverseZone, '1.168.192.in-addr.arpa');
    expect(s.binary(s.address), '11000000.10101000.00000001.00001010');
  });

  test('masks, odd prefixes, /31 and /32', () {
    expect(Subnet.parse('10.1.2.3 255.255.240.0').cidr, '10.1.0.0/20');
    expect(Subnet.parse('10.1.2.3/255.255.255.252').prefix, 30);
    expect(Subnet.parse('172.20.5.9/22').cidr, '172.20.4.0/22');
    expect(Subnet.parse('172.20.5.9/22').reverseZone, isNull);
    final p2p = Subnet.parse('10.0.0.1/31');
    expect(p2p.hosts.$3, BigInt.two);
    expect(p2p.format(p2p.hosts.$1), '10.0.0.0');
    final one = Subnet.parse('8.8.8.8/32');
    expect(one.hosts.$3, BigInt.one);
    expect(one.kind, 'Public');
    expect(Subnet.parse('0.0.0.0/0').size, BigInt.from(4294967296));
    expect(Subnet.parse('100.70.1.1/10').kind, contains('carrier-grade NAT'));
    expect(Subnet.parse('169.254.9.9/16').kind, startsWith('Link-local'));
  });

  test('what is not a subnet says why', () {
    String why(String s) {
      try {
        Subnet.parse(s);
        return 'parsed';
      } on FormatException catch (e) {
        return e.message;
      }
    }

    expect(why(''), 'Enter an address with its prefix');
    expect(
      why('192.168.1.10'),
      'Add the prefix length or the mask: 192.168.1.10/24',
    );
    expect(why('2001:db8::1'), 'Add the prefix length: 2001:db8::1/64');
    expect(why('192.168.1.300/24'), '192.168.1.300 is not an IPv4 address');
    expect(why('192.168.1.1/33'), contains('is not a prefix length (0–32)'));
    expect(why('192.168.1.1 255.0.255.0'), contains('not contiguous'));
    expect(why('2001:db8::1/129'), '129 is not a prefix length (0–128)');
  });

  test('IPv6', () {
    final s = Subnet.parse('2001:db8:85a3::8a2e:370:7334/64');
    expect(s.cidr, '2001:db8:85a3::/64');
    expect(s.format(s.last), '2001:db8:85a3:0:ffff:ffff:ffff:ffff');
    expect(s.kind, 'Documentation');
    expect(s.reverseZone, '0.0.0.0.3.a.5.8.8.b.d.0.1.0.0.2.ip6.arpa');
    expect(s.networks64, BigInt.one);
    expect(Subnet.countText(s.size), '2^64 (18.4 quintillion)');
    expect(s.expanded(s.network), '2001:0db8:85a3:0000:0000:0000:0000:0000');
    final site = Subnet.parse('2a02:6b8::1%en0/56');
    expect(site.cidr, '2a02:6b8::/56');
    expect(site.networks64, BigInt.from(256));
    expect(site.kind, 'Global unicast (public)');
    expect(Subnet.parse('fd12:3456::1/48').kind, 'Unique local (private)');
    expect(Subnet.parse('fe80::1/64').kind, 'Link-local');
    expect(Subnet.parse('64:ff9b::808:808/96').kind, startsWith('NAT64'));
    expect(Subnet.parse('::/0').format(BigInt.zero), '::');
    expect(
      Subnet.countText(Subnet.parse('::/0').size),
      '2^128 (340 undecillion)',
    );
    // RFC 5952: a single zero group is not compressed; the first longest run is.
    expect(
      Subnet.parse('2001:db8:0:1:0:0:0:1/128').cidr,
      '2001:db8:0:1::1/128',
    );
    expect(Subnet.parse('2001:0:0:1:0:0:1:1/128').cidr, '2001::1:0:0:1:1/128');
  });

  test('splits', () {
    final s = Subnet.parse('192.168.1.0/24');
    expect(
      [for (final n in s.split(26)) n.cidr],
      [
        '192.168.1.0/26',
        '192.168.1.64/26',
        '192.168.1.128/26',
        '192.168.1.192/26',
      ],
    );
    expect(s.split(24), isEmpty);
    expect(s.split(32).length, 64);
    final v6 = Subnet.parse('2001:db8::/48');
    expect(v6.split(64).map((n) => n.cidr).take(2), [
      '2001:db8::/64',
      '2001:db8:0:1::/64',
    ]);
  });

  test('counts', () {
    expect(Subnet.countText(BigInt.from(254)), '254');
    expect(Subnet.countText(BigInt.from(16777214)), '16,777,214');
    expect(Subnet.countText(BigInt.from(4294967296)), '4,294,967,296');
  });
}
