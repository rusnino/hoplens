import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/doctor/doctor_baseline.dart';
import 'package:hoplens/doctor/saved_runs.dart';
import 'package:shared_preferences/shared_preferences.dart';

String run(String gateway) => jsonEncode({
  'format': 'hoplens-doctor/1',
  'facts': {'gateway': gateway},
});

void main() {
  final store = DoctorBaseline.instance;
  final t = DateTime(2026, 12, 20, 10);

  setUp(() {
    SharedPreferences.setMockInitialValues({});
    store.reset();
  });

  test('a run per network and router, the closest one compared', () async {
    await store.save(
      run('192.168.1.1'),
      t,
      network: 'Wi-Fi · KAZTELECOM-AS',
      kind: 'Wi-Fi',
      gateway: '192.168.1.1',
    );
    await store.save(
      run('192.168.0.1'),
      t.add(const Duration(hours: 1)),
      network: 'Wi-Fi · KAZTELECOM-AS',
      kind: 'Wi-Fi',
      gateway: '192.168.0.1',
    );
    await store.save(
      run('10.0.0.1'),
      t.add(const Duration(hours: 2)),
      network: 'Mobile data · KAR-TEL',
      kind: 'Mobile data',
      gateway: '',
    );
    expect(store.runs, hasLength(3));

    SavedRun? pick(String network, String kind, String gateway) =>
        store.forNetwork(network: network, kind: kind, gateway: gateway);
    expect(
      pick('Wi-Fi · KAZTELECOM-AS', 'Wi-Fi', '192.168.1.1')!.gateway,
      '192.168.1.1',
    );
    // The same provider behind another router: that network's newest.
    expect(
      pick('Wi-Fi · KAZTELECOM-AS', 'Wi-Fi', '172.16.0.1')!.gateway,
      '192.168.0.1',
    );
    // No provider known (no internet): the router finds its run.
    expect(pick('Wi-Fi', 'Wi-Fi', '192.168.1.1')!.gateway, '192.168.1.1');
    // Another Wi-Fi: the newest on Wi-Fi.
    expect(
      pick('Wi-Fi · BEELINE', 'Wi-Fi', '10.1.1.1')!.gateway,
      '192.168.0.1',
    );
    // Nothing alike: the newest of all.
    expect(pick('Ethernet', 'Ethernet', '')!.network, 'Mobile data · KAR-TEL');

    // Saving again replaces that network's run.
    await store.save(
      run('192.168.1.1'),
      t.add(const Duration(hours: 3)),
      network: 'Wi-Fi · KAZTELECOM-AS',
      kind: 'Wi-Fi',
      gateway: '192.168.1.1',
    );
    expect(store.runs, hasLength(3));
    expect(store.runs.first.time, t.add(const Duration(hours: 3)));
    expect(
      store.exactly(network: 'Wi-Fi · KAZTELECOM-AS', gateway: '192.168.1.1'),
      same(store.runs.first),
    );

    // Kept across launches.
    store.reset();
    await store.load();
    expect(store.runs, hasLength(3));
    expect(store.runs.first.kind, 'Wi-Fi');
  });

  test('a computer\'s run is compared only when chosen', () async {
    await store.save(run('192.168.1.1'), t, network: 'ruslans-mac', file: true);
    expect(store.forNetwork(gateway: '192.168.1.1'), isNull);
    await store.save(run('192.168.1.1'), t, network: 'Wi-Fi', kind: 'Wi-Fi');
    expect(store.forNetwork(gateway: '192.168.1.1')!.file, isFalse);
    expect(store.runs, hasLength(2));
    await store.forget(store.runs.firstWhere((r) => r.file));
    expect(store.runs, hasLength(1));
  });

  test('at most ten, the oldest saved going first', () async {
    for (var i = 0; i < 12; i++) {
      await store.save(
        run('10.0.0.$i'),
        t.add(Duration(minutes: i)),
        network: 'Wi-Fi',
        gateway: '10.0.0.$i',
      );
    }
    expect(store.runs, hasLength(DoctorBaseline.max));
    expect(store.runs.last.gateway, '10.0.0.2');
  });

  test('the single run of v0.69–v0.72 becomes one of the list', () async {
    SharedPreferences.setMockInitialValues({
      'doctorBaseline': run('192.168.1.1'),
      'doctorBaselineTime': t.toIso8601String(),
    });
    await store.load();
    expect(store.runs.single.gateway, '192.168.1.1');
    expect(store.runs.single.time, t);
    expect(savedRunTitle(store.runs.single), 'A network');
    final prefs = await SharedPreferences.getInstance();
    expect(prefs.getString('doctorBaseline'), isNull);
    expect(prefs.getString('doctorRuns'), contains('192.168.1.1'));
  });

  test('the time hoplens doctor writes', () {
    expect(
      parseDoctorTime('2026-12-16 19:58 +0500')!.toUtc(),
      DateTime.utc(2026, 12, 16, 14, 58),
    );
    expect(parseDoctorTime('yesterday'), isNull);
  });
}
