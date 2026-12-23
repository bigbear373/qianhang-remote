import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:url_launcher/url_launcher_string.dart';

import 'package:flutter_hbb/models/platform_model.dart';

import 'qianhang_login.dart';
import 'qianhang_ui.dart';
import 'qianhang_update.dart';

/// 千行远程登录闸门：未登录 / 被管理员下线时拦截全部界面；已登录时展示 [child]，
/// 同时轮询设备心跳下发的管理员警告并弹窗提醒。
class QianHangAuthGate extends StatefulWidget {
  const QianHangAuthGate({Key? key, required this.child}) : super(key: key);

  final Widget child;

  @override
  State<QianHangAuthGate> createState() => _QianHangAuthGateState();
}

class _QianHangAuthGateState extends State<QianHangAuthGate> {
  Map<String, dynamic> _status = const {};
  Timer? _timer;
  String _shownWarning = '';
  bool _dialogOpen = false;
  bool _updateChecked = false;

  @override
  void initState() {
    super.initState();
    _load();
    _timer = Timer.periodic(const Duration(seconds: 2), (_) => _load());
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  void _load() {
    try {
      final v = jsonDecode(bind.qhRemoteStatus());
      if (v is Map<String, dynamic>) {
        if (mounted) {
          setState(() => _status = v);
        }
        _maybeShowWarning(v);
        _maybeCheckUpdate(v);
      }
    } catch (_) {}
  }

  bool get _loggedIn => _status['logged_in'] == true;
  bool get _blocked => _status['blocked'] == true;

  String _webUrl(String key, String fallback) {
    final v = (_status[key] ?? '').toString().trim();
    return v.isNotEmpty ? v : fallback;
  }

  Future<void> _openUrl(String url) async {
    try {
      await launchUrlString(url, mode: LaunchMode.externalApplication);
    } catch (_) {}
  }

  void _onLoggedIn(Map<String, dynamic> status) {
    _updateChecked = false;
    if (mounted) {
      setState(() => _status = status);
    }
    _load();
  }

  Future<void> _skipUpdate(String version, String today) async {
    try {
      await bind.qhRemoteSetPref(key: 'skipped_update_version', value: version);
      await bind.qhRemoteSetPref(key: 'skipped_update_day', value: today);
    } catch (_) {}
    if (mounted) {
      setState(() {
        _status = {
          ..._status,
          'skipped_update_version': version,
          'skipped_update_day': today,
        };
      });
    }
  }

  void _maybeCheckUpdate(Map<String, dynamic> v) {
    if (_updateChecked || _dialogOpen || v['logged_in'] != true || v['blocked'] == true) return;
    _updateChecked = true;
    Future.microtask(() async {
      final res = await qhCheckRemoteUpdate();
      if (!mounted || res['has_update'] != true) return;
      final latest = (res['latest'] ?? '').toString();
      final current = (res['current'] ?? '').toString();
      final today = qhToday();
      final skippedVer = (_status['skipped_update_version'] ?? '').toString();
      final skippedDay = (_status['skipped_update_day'] ?? '').toString();
      // 同一版本点了「稍后」：当天不再提醒（按天一次）。
      if (latest.isNotEmpty && latest == skippedVer && skippedDay == today) return;
      if (!mounted || _dialogOpen) return;
      final sizeText = qhFormatBytes(res['size']);
      final content = sizeText.isEmpty
          ? '当前版本 v$current'
          : '当前版本 v$current，安装包约 $sizeText';
      final go = await showDialog<bool>(
        context: context,
        builder: (ctx) => AlertDialog(
          title: Text(latest.isNotEmpty ? '发现新版本 v$latest' : '发现新版本'),
          content: Text(content),
          actions: [
            TextButton(
              onPressed: () => Navigator.of(ctx).pop(false),
              child: const Text('稍后'),
            ),
            ElevatedButton(
              onPressed: () => Navigator.of(ctx).pop(true),
              child: const Text('立即更新'),
            ),
          ],
        ),
      );
      if (go == true && mounted) {
        await showQianHangUpdateDialog(context, res);
      } else if (go == false) {
        await _skipUpdate(latest, today);
      }
    });
  }

  void _maybeShowWarning(Map<String, dynamic> v) {
    final w = v['warning'];
    if (w is! Map || _dialogOpen || !mounted) return;
    final id = (w['id'] ?? '').toString();
    if (id.isEmpty || id == _shownWarning) return;
    final title = (w['title'] ?? '').toString();
    final content = (w['content'] ?? '').toString();
    final createdAt = qhFormatTime((w['created_at'] ?? '').toString());
    _shownWarning = id;
    _dialogOpen = true;
    Future.microtask(() async {
      if (!mounted) {
        _dialogOpen = false;
        return;
      }
      await showDialog<void>(
        context: context,
        barrierDismissible: false,
        builder: (ctx) => AlertDialog(
          title: const Text('管理员警告'),
          content: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              if (title.isNotEmpty)
                Text(title, style: const TextStyle(fontWeight: FontWeight.w600)),
              if (content.isNotEmpty)
                Padding(padding: const EdgeInsets.only(top: 6), child: Text(content)),
              if (createdAt.isNotEmpty)
                Padding(
                  padding: const EdgeInsets.only(top: 8),
                  child: Text(
                    createdAt,
                    style: const TextStyle(fontSize: 12, color: qhSub),
                  ),
                ),
            ],
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.of(ctx).pop(),
              child: const Text('我知道了'),
            ),
          ],
        ),
      );
      try {
        await bind.qhRemoteAckWarning(id: id);
      } catch (_) {}
      _dialogOpen = false;
      _load();
    });
  }

  Widget _buildLogin() {
    return QianHangLoginPage(status: _status, onLoggedIn: _onLoggedIn);
  }

  Widget _buildBlocked() {
    final base = _webUrl('web_base', 'https://ai.qianhangdi.com');
    final reason = (_status['block_reason'] ?? '').toString();
    return Scaffold(
      backgroundColor: const Color(0xFFF7F9FC),
      body: Container(
        decoration: qhPageGradient(),
        child: SafeArea(
          child: Center(
            child: SingleChildScrollView(
              padding: const EdgeInsets.all(24),
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 420),
                child: QhCard(
                  padding: const EdgeInsets.fromLTRB(24, 28, 24, 24),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      const QianHangLogo(size: 56),
                      const SizedBox(height: 12),
                      const Text(
                        '千行远程',
                        style: TextStyle(fontSize: 18, fontWeight: FontWeight.w700, color: qhInk),
                      ),
                      const SizedBox(height: 20),
                      Container(
                        width: 48,
                        height: 48,
                        decoration: const BoxDecoration(color: qhDangerSoft, shape: BoxShape.circle),
                        child: const Icon(Icons.block, size: 26, color: qhDanger),
                      ),
                      const SizedBox(height: 12),
                      const Text(
                        '设备已被管理员下线',
                        style: TextStyle(fontSize: 17, fontWeight: FontWeight.w600, color: qhInk),
                      ),
                      if (reason.isNotEmpty)
                        Padding(
                          padding: const EdgeInsets.only(top: 8),
                          child: Text(
                            reason,
                            textAlign: TextAlign.center,
                            style: const TextStyle(color: qhSub, height: 1.5),
                          ),
                        ),
                      const SizedBox(height: 20),
                      Row(
                        children: [
                          Expanded(
                            child: OutlinedButton(
                              style: OutlinedButton.styleFrom(
                                minimumSize: const Size(0, 42),
                                shape: RoundedRectangleBorder(
                                    borderRadius: BorderRadius.circular(10)),
                              ),
                              onPressed: () => _openUrl('$base/remote-devices'),
                              child: const Text('去申诉'),
                            ),
                          ),
                          const SizedBox(width: 12),
                          Expanded(
                            child: FilledButton(
                              style: FilledButton.styleFrom(
                                backgroundColor: qhAccent,
                                minimumSize: const Size(0, 42),
                                shape: RoundedRectangleBorder(
                                    borderRadius: BorderRadius.circular(10)),
                              ),
                              onPressed: () async {
                                try {
                                  await bind.qhRemoteLogout();
                                } catch (_) {}
                                _load();
                              },
                              child: const Text('退出登录'),
                            ),
                          ),
                        ],
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    if (!_loggedIn) {
      return _buildLogin();
    }
    if (_blocked) {
      return _buildBlocked();
    }
    return widget.child;
  }
}
