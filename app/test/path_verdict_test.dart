import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/net/path_verdict.dart';

VerdictHop h(int ttl, int lost, double? ms, {int sent = 100}) =>
    (ttl: ttl, sent: sent, lost: lost, avgMs: ms);

void main() {
  test('loss that stops at a hop is ICMP rate limiting', () {
    final v = judgePath([
      h(1, 0, 1),
      h(2, 30, 9), // drops replies…
      h(3, 0, 10),
      h(4, 0, 11), // …but the target loses nothing
    ], targetTtl: 4);
    expect(v.severity, Severity.good);
    expect(v.headline, 'No loss to the target, 11 ms.');
    expect(v.of(2), HopLoss.limited);
    expect(
      v.detail,
      'Hop 2 drops some replies, but nothing is lost on the way to the '
      'target: it only limits the ICMP it sends.',
    );
  });

  test('loss that reaches the target starts where it carries on', () {
    final v = judgePath(
      [
        h(1, 0, 1),
        h(2, 40, 9), // rate limiting, not carried on
        h(3, 0, 10),
        h(4, 8, 12), // real loss starts here…
        h(5, 9, 13),
        h(6, 8, 14), // …and reaches the target
      ],
      targetTtl: 6,
      name: (ttl) => '10.0.0.$ttl',
    );
    expect(v.severity, Severity.problem);
    expect(v.headline, '8.0% loss reaches the target.');
    expect(v.detail, contains('It starts at hop 4 (10.0.0.4).'));
    expect(v.detail, contains('Loss at hop 2 before it is only ICMP'));
    expect(
      [v.of(2), v.of(4), v.of(5), v.of(6)],
      [HopLoss.limited, HopLoss.real, HopLoss.real, HopLoss.real],
    );
  });

  test('a little loss is a warning; silent hops are not loss', () {
    final v = judgePath([
      h(1, 0, 1),
      h(2, 100, null), // never answers: not counted
      h(3, 2, 20),
    ], targetTtl: 3);
    expect(v.severity, Severity.warning);
    expect(
      v.detail,
      'Earlier hops lose nothing: it is at the target or on the last link.',
    );
    expect(v.of(2), HopLoss.none);
  });

  test('where the delay is added', () {
    final v = judgePath([
      h(1, 0, 1),
      h(2, 0, 40), // a slow ICMP reply, not a step: later hops are faster
      h(3, 0, 5),
      h(4, 0, 160), // the long link
      h(5, 0, 162),
    ], targetTtl: 5);
    expect(v.severity, Severity.good);
    expect(
      v.detail,
      'Most of the delay is added at hop 4: +155 ms, often a long link.',
    );
  });

  test('a traceroute has too few probes to call loss', () {
    final v = judgePath([
      h(1, 0, 1, sent: 3),
      h(2, 1, 8, sent: 3),
    ], targetTtl: 2);
    expect(v.severity, Severity.warning);
    expect(v.headline, 'Some probes to the target went unanswered.');
  });

  test('a target that never answers', () {
    final v = judgePath(
      [h(1, 0, 1), h(2, 0, 9), h(3, 100, null)],
      targetTtl: null,
      name: (ttl) => '10.0.0.$ttl',
    );
    expect(v.severity, Severity.problem);
    expect(v.headline, 'The target does not answer.');
    expect(
      v.detail,
      contains('The last hop that answers is hop 2 (10.0.0.2).'),
    );
  });

  test('nothing measured yet', () {
    expect(judgePath(const [], targetTtl: null).severity, Severity.measuring);
  });
}
