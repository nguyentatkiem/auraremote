import 'package:flutter_test/flutter_test.dart';
import 'package:auraremote_mobile/main.dart';

void main() {
  testWidgets('AuraRemote Mobile renders empty host list', (tester) async {
    await tester.pumpWidget(const AuraRemoteMobileApp());
    expect(find.text('✦ AuraRemote'), findsOneWidget);
    expect(find.text('Thêm máy tính đầu tiên'), findsOneWidget);
  });
}
