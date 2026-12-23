import 'dart:async';
import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import 'package:flutter_hbb/models/platform_model.dart';

import 'qianhang_ui.dart';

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
  bool _installing = false;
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

  String get _sizeText {
    final raw = _st['size'] ?? widget.info['size'];
    final n = raw is num ? raw : num.tryParse('${raw ?? ''}') ?? 0;
    if (n <= 0) return '';
    return qhFormatBytes(n);
  }

  Future<void> _startDownload() async {
    if (_started) return;
    _started = true;
    setState(() {
      _installError = '';
      _installing = false;
    });
    try {
      await bind.qhRemoteDownloadUpdate();
    } catch (_) {}
    _poll();
  }

  Future<void> _install() async {
    final path = (_st['path'] ?? '').toString();
    if (path.isEmpty || _installing) return;
    setState(() {
      _installError = '';
      _installing = true;
    });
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
        setState(() {
          _installError = (res['error'] ?? '安装失败，请重试').toString();
          _installing = false;
        });
      }
    } on PlatformException catch (e) {
      String msg;
      if (e.code == 'need_permission') {
        msg = '请在系统设置中允许「千行远程」安装未知来源应用，返回后点击「重试」';
      } else if (e.code == 'not_found') {
        msg = '安装包不存在，请重新下载';
      } else {
        msg = '无法打开系统安装器，请重试';
      }
      if (mounted) {
        setState(() {
          _installError = msg;
          _installing = false;
        });
      }
    } catch (_) {
      if (mounted) {
        setState(() {
          _installError = '无法打开系统安装器，请重试';
          _installing = false;
        });
      }
    }
  }

  Widget _versionInfo() {
    final size = _sizeText;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _infoRow('当前版本', _current.isEmpty ? '—' : 'v$_current'),
        if (_latest.isNotEmpty) _infoRow('最新版本', 'v$_latest'),
        if (size.isNotEmpty) _infoRow('安装包大小', size),
      ],
    );
  }

  Widget _infoRow(String label, String value) {
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 3),
      child: Row(
        children: [
          Text(label, style: const TextStyle(fontSize: 13, color: qhSub)),
          const Spacer(),
          Text(value, style: const TextStyle(fontSize: 13, fontWeight: FontWeight.w600, color: qhInk)),
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final stage = (_st['stage'] ?? 'idle').toString();
    final percent = (_st['percent'] ?? 0) is num
        ? (_st['percent'] as num).toInt().clamp(0, 100)
        : 0;
    final error = (_st['error'] ?? '').toString();
    final message = (_st['message'] ?? '').toString();
    final downloading = stage == 'downloading';
    final ready = stage == 'ready';
    final installing = stage == 'installing' || _installing;

    Widget body;
    if (downloading || installing) {
      body = Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _versionInfo(),
          const SizedBox(height: 12),
          LinearProgressIndicator(
            value: downloading ? percent / 100 : null,
            minHeight: 6,
            borderRadius: BorderRadius.circular(4),
          ),
          const SizedBox(height: 8),
          Text(
            installing
                ? '正在安装更新…'
                : '${message.isNotEmpty ? message : '正在下载更新…'}（$percent%）',
            textAlign: TextAlign.center,
            style: const TextStyle(fontSize: 13, color: qhSub),
          ),
        ],
      );
    } else if (ready) {
      body = Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _versionInfo(),
          const SizedBox(height: 10),
          const Text(
            '更新包已下载完成，点击「立即安装」完成更新',
            textAlign: TextAlign.center,
            style: TextStyle(fontSize: 13, color: qhSub),
          ),
          if (_installError.isNotEmpty) QhErrorBox(message: _installError, margin: const EdgeInsets.only(top: 10)),
        ],
      );
    } else if (stage == 'error') {
      body = Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _versionInfo(),
          const SizedBox(height: 10),
          QhErrorBox(message: error.isNotEmpty ? error : '更新失败，请重试'),
        ],
      );
    } else {
      body = Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _versionInfo(),
          const SizedBox(height: 10),
          const Text(
            '点击「立即更新」下载并安装新版本',
            textAlign: TextAlign.center,
            style: TextStyle(fontSize: 13, color: qhSub),
          ),
        ],
      );
    }

    final List<Widget> actions;
    if (ready) {
      actions = [
        TextButton(
          onPressed: _installing ? null : () => Navigator.of(context).pop(),
          child: const Text('稍后'),
        ),
        ElevatedButton(
          onPressed: _installing ? null : _install,
          child: Text(_installError.isNotEmpty ? '重试' : '立即安装'),
        ),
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
