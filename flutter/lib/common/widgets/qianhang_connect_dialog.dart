import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:url_launcher/url_launcher_string.dart';

import 'package:flutter_hbb/models/platform_model.dart';

/// 每次连接前弹出：先选免费 P2P 或中继付费（可选档位、显示余额与去充值），确认后写入模式并继续连接。
Future<bool> showQianHangConnectModeDialog(BuildContext context) async {
  final res = await showDialog<bool>(
    context: context,
    barrierDismissible: false,
    builder: (_) => const _QianHangConnectDialog(),
  );
  return res == true;
}

class _QianHangConnectDialog extends StatefulWidget {
  const _QianHangConnectDialog({Key? key}) : super(key: key);

  @override
  State<_QianHangConnectDialog> createState() => _QianHangConnectDialogState();
}

class _QianHangConnectDialogState extends State<_QianHangConnectDialog> {
  Map<String, dynamic> _status = const {};
  List<Map<String, dynamic>> _tiers = [];
  bool _loading = true;
  bool _busy = false;
  String _mode = 'free';
  String _selectedPublicId = '';
  double? _balanceYuan;
  String _error = '';

  bool get _loggedIn => _status['logged_in'] == true;

  @override
  void initState() {
    super.initState();
    try {
      final v = jsonDecode(bind.qhRemoteStatus());
      if (v is Map<String, dynamic>) {
        _status = v;
        _mode = v['mode'] == 'paid' ? 'paid' : 'free';
        _selectedPublicId = (v['product_public_id'] ?? '').toString();
      }
    } catch (_) {}
    _load();
  }

  Future<void> _load() async {
    List<Map<String, dynamic>> tiers = [];
    double? balance;
    try {
      final raw = await bind.qhRemoteTiers();
      final v = jsonDecode(raw);
      if (v is Map<String, dynamic> && v['ok'] == true && v['items'] is List) {
        tiers = (v['items'] as List)
            .whereType<Map>()
            .map((e) => Map<String, dynamic>.from(e))
            .toList();
      }
    } catch (_) {}
    try {
      final raw = await bind.qhRemoteBalance();
      final v = jsonDecode(raw);
      if (v is Map<String, dynamic> && v['ok'] == true) {
        double parse(dynamic x) => double.tryParse(x?.toString() ?? '') ?? 0;
        balance = parse(v['balance']) + parse(v['gift_balance']) - parse(v['frozen']);
      }
    } catch (_) {}
    if (!mounted) return;
    setState(() {
      _tiers = tiers;
      _balanceYuan = balance;
      if (tiers.isNotEmpty &&
          !tiers.any((t) => (t['product_public_id'] ?? '').toString() == _selectedPublicId)) {
        _selectedPublicId = (tiers.first['product_public_id'] ?? '').toString();
      }
      _loading = false;
    });
  }

  Map<String, dynamic>? get _selectedTier {
    if (_tiers.isEmpty) return null;
    for (final t in _tiers) {
      if ((t['product_public_id'] ?? '').toString() == _selectedPublicId) return t;
    }
    return _tiers.first;
  }

  bool get _balanceInsufficient => _balanceYuan != null && _balanceYuan! <= 0;

  bool get _canConfirm {
    if (_busy || !_loggedIn || _loading) return false;
    if (_mode == 'free') return true;
    final tier = _selectedTier;
    if (tier == null) return false;
    return !_balanceInsufficient;
  }

  Future<void> _confirm() async {
    if (!_canConfirm) return;
    setState(() {
      _busy = true;
      _error = '';
    });
    String raw;
    if (_mode == 'free') {
      raw = await bind.qhRemoteSetMode(
        mode: 'free',
        productId: 0,
        productPublicId: '',
        tierName: '',
        maxMinutes: 0,
      );
    } else {
      final tier = _selectedTier!;
      raw = await bind.qhRemoteSetMode(
        mode: 'paid',
        productId: (tier['product_id'] as num?)?.toInt() ?? 0,
        productPublicId: (tier['product_public_id'] ?? '').toString(),
        tierName: (tier['name'] ?? '').toString(),
        maxMinutes: (tier['max_minutes_default'] as num?)?.toInt() ?? 60,
      );
    }
    if (!mounted) return;
    try {
      final v = jsonDecode(raw);
      if (v is Map<String, dynamic> && v['ok'] == true) {
        Navigator.of(context).pop(true);
        return;
      }
      setState(() {
        _busy = false;
        _error = (v is Map ? v['error'] : null)?.toString() ?? '设置连接模式失败';
      });
    } catch (e) {
      setState(() {
        _busy = false;
        _error = '设置连接模式失败：$e';
      });
    }
  }

  Future<void> _openRecharge() async {
    final url = (_status['recharge_url'] ?? '').toString().trim();
    try {
      await launchUrlString(
        url.isNotEmpty ? url : 'https://ai.qianhangdi.com/recharge',
        mode: LaunchMode.externalApplication,
      );
    } catch (_) {}
  }

  Widget _tierTile(Map<String, dynamic> tier) {
    final publicId = (tier['product_public_id'] ?? '').toString();
    final name = (tier['name'] ?? '').toString();
    final mbps = tier['bandwidth_mbps'];
    final micro = (tier['price_micro_per_minute'] as num?)?.toDouble() ?? 0;
    final price = (micro / 1000000).toStringAsFixed(2);
    return RadioListTile<String>(
      value: publicId,
      groupValue: _selectedPublicId,
      dense: true,
      onChanged: _busy
          ? null
          : (v) => setState(() => _selectedPublicId = (v ?? '').toString()),
      title: Text('$name · ${mbps}M · ¥$price/分钟'),
    );
  }

  @override
  Widget build(BuildContext context) {
    final errorStyle = TextStyle(color: Theme.of(context).colorScheme.error);
    return Dialog(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 400),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(20, 18, 20, 12),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              const Text(
                '选择连接方式',
                style: TextStyle(fontSize: 16, fontWeight: FontWeight.w600),
              ),
              const SizedBox(height: 6),
              if (!_loggedIn)
                const Padding(
                  padding: EdgeInsets.only(bottom: 6),
                  child: Text('请先登录千行远程账号'),
                ),
              RadioListTile<String>(
                value: 'free',
                groupValue: _mode,
                dense: true,
                contentPadding: EdgeInsets.zero,
                onChanged: _busy ? null : (v) => setState(() => _mode = 'free'),
                title: const Text('免费 P2P'),
                subtitle: const Text('直连免费'),
              ),
              RadioListTile<String>(
                value: 'paid',
                groupValue: _mode,
                dense: true,
                contentPadding: EdgeInsets.zero,
                onChanged: (_busy || !_loggedIn)
                    ? null
                    : (v) => setState(() => _mode = 'paid'),
                title: const Text('中继付费'),
                subtitle: const Text('仅控制端计费'),
              ),
              if (_mode == 'paid') ...[
                if (_loading)
                  const Padding(
                    padding: EdgeInsets.symmetric(vertical: 8),
                    child: Center(child: SizedBox(width: 18, height: 18, child: CircularProgressIndicator(strokeWidth: 2))),
                  )
                else ...[
                  ..._tiers.map(_tierTile),
                  if (_tiers.isEmpty)
                    const Padding(
                      padding: EdgeInsets.symmetric(vertical: 4),
                      child: Text('暂无可用档位'),
                    ),
                  Padding(
                    padding: const EdgeInsets.only(left: 4, top: 2),
                    child: Row(
                      children: [
                        Expanded(
                          child: Text(
                            _balanceYuan != null
                                ? (_balanceInsufficient
                                    ? '余额 ¥${_balanceYuan!.toStringAsFixed(2)}（余额不足）'
                                    : '余额 ¥${_balanceYuan!.toStringAsFixed(2)}')
                                : '余额 —',
                            style: _balanceInsufficient ? errorStyle : null,
                          ),
                        ),
                        TextButton(
                          onPressed: _busy ? null : _openRecharge,
                          child: const Text('去充值'),
                        ),
                      ],
                    ),
                  ),
                ],
              ],
              if (_error.isNotEmpty)
                Padding(
                  padding: const EdgeInsets.only(top: 6),
                  child: Text(_error, style: errorStyle),
                ),
              const SizedBox(height: 8),
              Row(
                mainAxisAlignment: MainAxisAlignment.end,
                children: [
                  TextButton(
                    onPressed: _busy ? null : () => Navigator.of(context).pop(false),
                    child: const Text('取消'),
                  ),
                  const SizedBox(width: 8),
                  ElevatedButton(
                    onPressed: _canConfirm ? _confirm : null,
                    child: _busy
                        ? const SizedBox(width: 16, height: 16, child: CircularProgressIndicator(strokeWidth: 2))
                        : const Text('开始连接'),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}
