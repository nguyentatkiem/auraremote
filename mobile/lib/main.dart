import 'dart:convert';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:mobile_scanner/mobile_scanner.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:webview_flutter/webview_flutter.dart';

void main() {
  WidgetsFlutterBinding.ensureInitialized();
  runApp(const AuraRemoteMobileApp());
}

class AuraRemoteMobileApp extends StatelessWidget {
  const AuraRemoteMobileApp({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'AuraRemote',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(
        useMaterial3: true,
        brightness: Brightness.dark,
        scaffoldBackgroundColor: const Color(0xFF070B14),
        colorScheme: const ColorScheme.dark(
          primary: Color(0xFF38BDF8),
          secondary: Color(0xFF818CF8),
          surface: Color(0xFF0E1526),
        ),
        cardTheme: CardThemeData(
          color: const Color(0xFF141E35),
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(16),
            side: BorderSide(color: Colors.blueGrey.withValues(alpha: 0.25)),
          ),
        ),
      ),
      home: const HostListScreen(),
    );
  }
}

class SavedHost {
  final String id;
  final String name;
  final String url;
  final String pin;
  final String mode; // Internet | Tailscale | LAN

  SavedHost({
    required this.id,
    required this.name,
    required this.url,
    required this.pin,
    required this.mode,
  });

  Map<String, dynamic> toJson() => {
        'id': id,
        'name': name,
        'url': url,
        'pin': pin,
        'mode': mode,
      };

  factory SavedHost.fromJson(Map<String, dynamic> j) => SavedHost(
        id: j['id'] ?? '',
        name: j['name'] ?? 'Máy tính',
        url: j['url'] ?? '',
        pin: j['pin'] ?? '',
        mode: j['mode'] ?? 'Internet',
      );

  String buildConnectUrl() {
    var clean = url.trim();
    if (!clean.startsWith('http://') && !clean.startsWith('https://')) {
      clean = 'https://$clean';
    }
    if (clean.contains('token=')) return clean;
    final sep = clean.contains('?') ? '&' : '?';
    return pin.trim().isEmpty
        ? clean
        : '$clean${sep}token=${Uri.encodeComponent(pin.trim())}';
  }
}

class HostListScreen extends StatefulWidget {
  const HostListScreen({super.key});

  @override
  State<HostListScreen> createState() => _HostListScreenState();
}

class _HostListScreenState extends State<HostListScreen> {
  static const _prefsKey = 'auraremote_saved_hosts_v1';
  List<SavedHost> _hosts = [];

  @override
  void initState() {
    super.initState();
    _loadHosts();
  }

  Future<void> _loadHosts() async {
    final prefs = await SharedPreferences.getInstance();
    final raw = prefs.getString(_prefsKey);
    if (raw != null) {
      final list = (jsonDecode(raw) as List)
          .map((e) => SavedHost.fromJson(Map<String, dynamic>.from(e)))
          .toList();
      setState(() => _hosts = list);
    }
  }

  Future<void> _saveHosts() async {
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString(
      _prefsKey,
      jsonEncode(_hosts.map((h) => h.toJson()).toList()),
    );
  }

  void _openConnect(SavedHost host) {
    Navigator.of(context).push(
      MaterialPageRoute(builder: (_) => RemoteSessionScreen(host: host)),
    );
  }

  Future<void> _scanQrAndConnect() async {
    final scanned = await Navigator.of(context).push<String>(
      MaterialPageRoute(builder: (_) => const QrScanScreen()),
    );
    if (scanned == null || scanned.trim().isEmpty) return;

    final raw = scanned.trim();
    final uri = Uri.tryParse(raw);
    final pin = uri?.queryParameters['token'] ?? '';
    final isInternet = raw.contains('trycloudflare.com') ||
        (uri != null &&
            !uri.host.startsWith('192.168.') &&
            !uri.host.startsWith('10.') &&
            !uri.host.startsWith('127.'));
    final mode = raw.contains('.ts.net')
        ? 'Tailscale'
        : isInternet
            ? 'Internet'
            : 'LAN';

    final host = SavedHost(
      id: DateTime.now().millisecondsSinceEpoch.toString(),
      name: uri?.host.isNotEmpty == true ? 'Host (${uri!.host})' : 'Máy Host QR',
      url: raw,
      pin: pin,
      mode: mode,
    );
    setState(() => _hosts.insert(0, host));
    await _saveHosts();
    _openConnect(host);
  }

  void _showAddHostDialog() {
    final nameCtrl = TextEditingController(text: 'MacBook Pro');
    final urlCtrl = TextEditingController();
    final pinCtrl = TextEditingController();
    String mode = 'Internet';

    showModalBottomSheet(
      context: context,
      isScrollControlled: true,
      backgroundColor: const Color(0xFF0E1526),
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(24)),
      ),
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, setModalState) => Padding(
          padding: EdgeInsets.only(
            left: 20,
            right: 20,
            top: 22,
            bottom: MediaQuery.of(ctx).viewInsets.bottom + 24,
          ),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              const Text(
                '✦ Thêm máy tính điều khiển từ xa',
                style: TextStyle(fontSize: 18, fontWeight: FontWeight.w800),
              ),
              const SizedBox(height: 6),
              const Text(
                'Dán link Internet (--internet), Tailscale hoặc LAN hiển thị trên máy chủ AuraRemote.',
                style: TextStyle(fontSize: 13, color: Color(0xFF94A3B8)),
              ),
              const SizedBox(height: 14),
              SegmentedButton<String>(
                segments: const [
                  ButtonSegment(value: 'Internet', label: Text('🌐 4G/Internet')),
                  ButtonSegment(value: 'Tailscale', label: Text('🔒 Tailscale')),
                  ButtonSegment(value: 'LAN', label: Text('📶 Wi-Fi LAN')),
                ],
                selected: {mode},
                onSelectionChanged: (s) => setModalState(() => mode = s.first),
              ),
              const SizedBox(height: 14),
              TextField(
                controller: nameCtrl,
                decoration: const InputDecoration(
                  labelText: 'Tên gợi nhớ',
                  border: OutlineInputBorder(),
                ),
              ),
              const SizedBox(height: 12),
              TextField(
                controller: urlCtrl,
                keyboardType: TextInputType.url,
                decoration: const InputDecoration(
                  labelText: 'URL máy Host (VD: https://xxx.trycloudflare.com)',
                  border: OutlineInputBorder(),
                ),
              ),
              const SizedBox(height: 12),
              TextField(
                controller: pinCtrl,
                obscureText: true,
                decoration: const InputDecoration(
                  labelText: 'Pairing PIN (bỏ trống nếu URL đã kèm ?token=)',
                  border: OutlineInputBorder(),
                ),
              ),
              const SizedBox(height: 18),
              SizedBox(
                width: double.infinity,
                height: 50,
                child: FilledButton.icon(
                  onPressed: () async {
                    if (urlCtrl.text.trim().isEmpty) return;
                    final host = SavedHost(
                      id: DateTime.now().millisecondsSinceEpoch.toString(),
                      name: nameCtrl.text.trim().isEmpty
                          ? 'Máy Host'
                          : nameCtrl.text.trim(),
                      url: urlCtrl.text.trim(),
                      pin: pinCtrl.text.trim(),
                      mode: mode,
                    );
                    setState(() => _hosts.insert(0, host));
                    await _saveHosts();
                    if (ctx.mounted) Navigator.pop(ctx);
                    _openConnect(host);
                  },
                  icon: const Icon(Icons.bolt),
                  label: const Text(
                    'Lưu & Kết nối ngay',
                    style: TextStyle(fontSize: 15, fontWeight: FontWeight.w700),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        backgroundColor: const Color(0xFF0A101E),
        title: const Row(
          children: [
            Text(
              '✦ AuraRemote',
              style: TextStyle(
                fontWeight: FontWeight.w800,
                color: Color(0xFF38BDF8),
              ),
            ),
            SizedBox(width: 8),
            Chip(
              label: Text('Mobile v1.0', style: TextStyle(fontSize: 11)),
              visualDensity: VisualDensity.compact,
            ),
          ],
        ),
        actions: [
          IconButton(
            icon: const Icon(Icons.qr_code_scanner_rounded,
                color: Color(0xFF38BDF8)),
            tooltip: 'Quét mã QR kết nối nhanh',
            onPressed: _scanQrAndConnect,
          ),
        ],
      ),
      body: _hosts.isEmpty
          ? Center(
              child: Padding(
                padding: const EdgeInsets.all(28),
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Container(
                      padding: const EdgeInsets.all(22),
                      decoration: BoxDecoration(
                        color: const Color(0xFF141E35),
                        borderRadius: BorderRadius.circular(24),
                        border: Border.all(
                          color: const Color(0xFF38BDF8).withValues(alpha: 0.4),
                        ),
                      ),
                      child: const Icon(
                        Icons.desktop_mac_rounded,
                        size: 56,
                        color: Color(0xFF38BDF8),
                      ),
                    ),
                    const SizedBox(height: 18),
                    const Text(
                      'Điều khiển máy tính từ xa qua Internet',
                      textAlign: TextAlign.center,
                      style:
                          TextStyle(fontSize: 20, fontWeight: FontWeight.w800),
                    ),
                    const SizedBox(height: 8),
                    const Text(
                      'Chạy "auraremote --internet" trên máy Mac/Windows/Linux để lấy link 4G/5G, sau đó thêm vào đây để kết nối 1 chạm.',
                      textAlign: TextAlign.center,
                      style: TextStyle(
                        fontSize: 14,
                        color: Color(0xFF94A3B8),
                        height: 1.5,
                      ),
                    ),
                    const SizedBox(height: 22),
                    SizedBox(
                      width: double.infinity,
                      height: 52,
                      child: FilledButton.icon(
                        onPressed: _scanQrAndConnect,
                        icon: const Icon(Icons.qr_code_scanner_rounded),
                        label: const Text(
                          '📷 Quét mã QR kết nối ngay',
                          style: TextStyle(
                              fontSize: 15, fontWeight: FontWeight.w700),
                        ),
                      ),
                    ),
                    const SizedBox(height: 12),
                    SizedBox(
                      width: double.infinity,
                      height: 48,
                      child: OutlinedButton.icon(
                        onPressed: _showAddHostDialog,
                        icon: const Icon(Icons.add_rounded),
                        label: const Text(
                          'Thêm máy tính đầu tiên',
                          style: TextStyle(
                              fontSize: 14, fontWeight: FontWeight.w700),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            )
          : ListView.builder(
              padding: const EdgeInsets.all(16),
              itemCount: _hosts.length,
              itemBuilder: (ctx, i) {
                final h = _hosts[i];
                return Card(
                  margin: const EdgeInsets.only(bottom: 12),
                  child: ListTile(
                    contentPadding: const EdgeInsets.symmetric(
                      horizontal: 16,
                      vertical: 10,
                    ),
                    leading: CircleAvatar(
                      backgroundColor:
                          const Color(0xFF38BDF8).withValues(alpha: 0.16),
                      child: const Icon(Icons.computer_rounded,
                          color: Color(0xFF38BDF8)),
                    ),
                    title: Text(
                      h.name,
                      style: const TextStyle(
                          fontWeight: FontWeight.w700, fontSize: 16),
                    ),
                    subtitle: Text(
                      '${h.mode} • ${h.url}',
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(color: Color(0xFF94A3B8)),
                    ),
                    trailing: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        IconButton(
                          icon: const Icon(Icons.delete_outline,
                              color: Colors.redAccent),
                          onPressed: () async {
                            setState(() => _hosts.removeAt(i));
                            await _saveHosts();
                          },
                        ),
                        FilledButton(
                          onPressed: () => _openConnect(h),
                          child: const Text('Kết nối'),
                        ),
                      ],
                    ),
                    onTap: () => _openConnect(h),
                  ),
                );
              },
            ),
      floatingActionButton: _hosts.isEmpty
          ? null
          : FloatingActionButton.extended(
              onPressed: _showAddHostDialog,
              icon: const Icon(Icons.add),
              label: const Text('Thêm máy'),
            ),
    );
  }
}

class RemoteSessionScreen extends StatefulWidget {
  final SavedHost host;
  const RemoteSessionScreen({super.key, required this.host});

  @override
  State<RemoteSessionScreen> createState() => _RemoteSessionScreenState();
}

class _RemoteSessionScreenState extends State<RemoteSessionScreen> {
  late final WebViewController _controller;
  bool _isLandscape = false;
  bool _loading = true;

  @override
  void initState() {
    super.initState();
    _controller = WebViewController()
      ..setJavaScriptMode(JavaScriptMode.unrestricted)
      ..setBackgroundColor(const Color(0xFF070B14))
      ..setNavigationDelegate(
        NavigationDelegate(
          onPageFinished: (_) {
            if (mounted) setState(() => _loading = false);
          },
        ),
      )
      ..loadRequest(Uri.parse(widget.host.buildConnectUrl()));
  }

  @override
  void dispose() {
    SystemChrome.setPreferredOrientations(DeviceOrientation.values);
    SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
    super.dispose();
  }

  void _toggleOrientation() {
    setState(() => _isLandscape = !_isLandscape);
    if (_isLandscape) {
      SystemChrome.setPreferredOrientations([
        DeviceOrientation.landscapeLeft,
        DeviceOrientation.landscapeRight,
      ]);
      SystemChrome.setEnabledSystemUIMode(SystemUiMode.immersiveSticky);
    } else {
      SystemChrome.setPreferredOrientations([DeviceOrientation.portraitUp]);
      SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
    }
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: _isLandscape
          ? null
          : AppBar(
              backgroundColor: const Color(0xFF0A101E),
              title: Text(widget.host.name,
                  style: const TextStyle(fontSize: 15, fontWeight: FontWeight.w700)),
              actions: [
                IconButton(
                  icon: const Icon(Icons.screen_rotation_rounded),
                  tooltip: 'Xoay ngang toàn màn hình',
                  onPressed: _toggleOrientation,
                ),
                IconButton(
                  icon: const Icon(Icons.refresh_rounded),
                  tooltip: 'Tải lại',
                  onPressed: () => _controller.reload(),
                ),
              ],
            ),
      body: Stack(
        children: [
          SafeArea(
            top: !_isLandscape,
            bottom: false,
            child: WebViewWidget(controller: _controller),
          ),
          if (_loading)
            const Center(
              child: CircularProgressIndicator(color: Color(0xFF38BDF8)),
            ),
          if (_isLandscape)
            Positioned(
              top: 8,
              left: 8,
              child: SafeArea(
                child: GestureDetector(
                  onTap: _toggleOrientation,
                  child: Container(
                    width: 32,
                    height: 32,
                    decoration: BoxDecoration(
                      color: const Color(0x990A101E),
                      borderRadius: BorderRadius.circular(16),
                      border: Border.all(
                        color: const Color(0xFF38BDF8).withValues(alpha: 0.45),
                      ),
                    ),
                    child: const Icon(
                      Icons.screen_rotation_rounded,
                      size: 16,
                      color: Colors.white70,
                    ),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class QrScanScreen extends StatefulWidget {
  const QrScanScreen({super.key});

  @override
  State<QrScanScreen> createState() => _QrScanScreenState();
}

class _QrScanScreenState extends State<QrScanScreen> {
  bool _handled = false;

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        backgroundColor: const Color(0xFF0A101E),
        title: const Text('Quét mã QR AuraRemote'),
      ),
      body: Stack(
        children: [
          MobileScanner(
            onDetect: (capture) {
              if (_handled) return;
              for (final barcode in capture.barcodes) {
                final val = barcode.rawValue;
                if (val != null && val.startsWith('http')) {
                  _handled = true;
                  Navigator.of(context).pop(val);
                  break;
                }
              }
            },
          ),
          Center(
            child: Container(
              width: 240,
              height: 240,
              decoration: BoxDecoration(
                border: Border.all(color: const Color(0xFF38BDF8), width: 3),
                borderRadius: BorderRadius.circular(20),
              ),
            ),
          ),
          const Positioned(
            bottom: 40,
            left: 20,
            right: 20,
            child: Text(
              'Hướng camera vào mã QR trên Menu Bar macOS hoặc Terminal máy Host',
              textAlign: TextAlign.center,
              style: TextStyle(
                color: Colors.white,
                fontSize: 14,
                fontWeight: FontWeight.w600,
                backgroundColor: Color(0x99070B14),
              ),
            ),
          ),
        ],
      ),
    );
  }
}
