import 'dart:async';
import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import 'package:flutter_hbb/models/platform_model.dart';

/// 客户端内自更新（2026-12-23）：检查平台 latest.json、下载、安装。
Future<Map<String, dynamic>> qhCheckRemoteUpdate() async {
  try {
    final raw = await bind.qhRemoteCheckUpdate();
    final v = jsonDecode(raw);
    if (v is Map<String, dynamic>) return v;
  } catch (_) {}
  return const {'ok': false, 'error': '检查更新失败'};
}

Map<String, dynamic> qhUpdateStatus() {
  try {
    final v = jsonDecode(bind.qhRemoteUpdateStatus());
    if (v is Map<String, dynamic>) return v;
  } catch (_) {}
  return const {'ok': true, 'stage': 'idle', 'percent': 0};
}

/// 弹出更新对话框；下载完成后可点击安装（桌面端安装后自动重启，Android 调起系统安装器）。
Future<void> showQianHangUpdateDialog(
  BuildContext context,
  Map<String, dynamic> info,
) {
  return showDialog<void>(
    context: context,
    barrierDismissible: false,
    builder: (_) => _QianHangUpdateDialog(info: info),
  );
}

class _QianHangUpdateDialog extends StatefulWidget {
  const _QianHangUpdateDialog({required this.info});

  final Map<String, dynamic> info;

  @override
  State<_QianHangUpdateDialog> createState() => _QianHangUpdateDialogState();
}

class _QianHangUpdateDialogState extends State<_QianHangUpdateDialog> {
  Map<String, dynamic> _st = qhUpdateStatus();
  Timer? _timer;
  bool _started = false;
  String _installError = '';

  @override
  void initState() {
    super.initState();
    _timer = Timer.periodic(const Duration(milliseconds: 500), (_) => _poll());
    _poll();
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  void _poll() {
    final st = qhUpdateStatus();
    if (st['stage'] == 'idle' && _started) return;
    if (mounted) {
      setState(() => _st = st);
    }
  }

  String get _latest {
    final v = (_st['latest'] ?? widget.info['latest'] ?? '').toString();
    return v;
  }

  String get _current {
    final v = (_st['current'] ?? widget.info['current'] ?? '').toString();
    return v;
  }

  Future<void> _startDownload() async {
    if (_started) return;
    _started = true;
    try {
      await bind.qhRemoteDownloadUpdate();
    } catch (_) {}
    _poll();
  }

  Future<void> _install() async {
    final path = (_st['path'] ?? '').toString();
    if (path.isEmpty) return;
    setState(() => _installError = '');
    try {
      if (defaultTargetPlatform == TargetPlatform.android) {
        await const MethodChannel('mChannel')
            .invokeMethod('qhdInstallApk', {'path': path});
        if (mounted) Navigator.of(context).pop();
        return;
      }
      final raw = await bind.qhRemoteInstallUpdate();
      Map<String, dynamic> res = const {};
      try {
        final v = jsonDecode(raw);
        if (v is Map<String, dynamic>) res = v;
      } catch (_) {}
      if (res['ok'] == false) {
        setState(() => _installError = (res['error'] ?? '安装失败').toString());
      }
    } catch (e) {
      setState(() => _installError = '安装失败：$e');
    }
  }

  @override
  Widget build(BuildContext context) {
    final stage = (_st['stage'] ?? 'idle').toString();
    final percent = (_st['percent'] ?? 0) is num
        ? (_st['percent'] as num).toInt()
        : 0;
    final error = (_st['error'] ?? '').toString();
    final message = (_st['message'] ?? '').toString();
    final downloading = stage == 'downloading';
    final ready = stage == 'ready';
    final installing = stage == 'installing';

    Widget body;
    if (downloading || installing) {
      body = Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          LinearProgressIndicator(value: downloading ? percent / 100 : null),
          const SizedBox(height: 10),
          Text(
            message.isNotEmpty ? message : (installing ? '正在安装更新…' : '正在下载更新…'),
            textAlign: TextAlign.center,
          ),
        ],
      );
    } else if (ready) {
      body = Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          const Text('更新包已下载完成'),
          if (_installError.isNotEmpty)
            Padding(
              padding: const EdgeInsets.only(top: 8),
              child: Text(
                _installError,
                style: TextStyle(color: Theme.of(context).colorScheme.error),
              ),
            ),
        ],
      );
    } else if (stage == 'error') {
      body = Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(
            error.isNotEmpty ? error : '更新失败',
            textAlign: TextAlign.center,
            style: TextStyle(color: Theme.of(context).colorScheme.error),
          ),
        ],
      );
    } else {
      body = Text('当前版本 v$_current，最新版本 v$_latest');
    }

    final List<Widget> actions;
    if (ready) {
      actions = [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('稍后'),
        ),
        ElevatedButton(onPressed: _install, child: const Text('立即安装')),
      ];
    } else if (stage == 'error') {
      actions = [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('关闭'),
        ),
        ElevatedButton(
          onPressed: () {
            _started = false;
            _startDownload();
          },
          child: const Text('重试'),
        ),
      ];
    } else if (downloading || installing) {
      actions = [
        TextButton(
          onPressed: downloading ? () => Navigator.of(context).pop() : null,
          child: const Text('关闭'),
        ),
      ];
    } else {
      actions = [
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('稍后'),
        ),
        ElevatedButton(onPressed: _startDownload, child: const Text('立即更新')),
      ];
    }

    return AlertDialog(
      title: Text(_latest.isNotEmpty ? '发现新版本 v$_latest' : '版本更新'),
      content: SizedBox(width: 320, child: body),
      actions: actions,
    );
  }
}
