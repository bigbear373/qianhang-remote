import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:url_launcher/url_launcher_string.dart';

import 'package:flutter_hbb/models/platform_model.dart';

import 'qianhang_ui.dart';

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
  bool _loadingBalance = true;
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
    _loadTiers();
    _loadBalance();
  }

  Future<void> _loadTiers() async {
    List<Map<String, dynamic>> tiers = [];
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
    if (!mounted) return;
    setState(() {
      _tiers = tiers;
      if (tiers.isNotEmpty &&
          !tiers.any((t) => (t['product_public_id'] ?? '').toString() == _selectedPublicId)) {
        _selectedPublicId = (tiers.first['product_public_id'] ?? '').toString();
      }
      _loading = false;
    });
  }

  Future<void> _loadBalance() async {
    if (!_loggedIn) {
      if (mounted) {
        setState(() => _loadingBalance = false);
      }
      return;
    }
    double? balance;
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
      _balanceYuan = balance;
      _loadingBalance = false;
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

  String _friendlyError(String raw) {
    final lower = raw.toLowerCase();
    if (raw.contains('余额不足')) return '账户余额不足，请先充值后再使用中继付费';
    if (raw.contains('同时最多')) return '已有其他远程会话正在进行，请稍后重试';
    if (raw.contains('登录') || lower.contains('401') || raw.contains('授权')) {
      return '登录状态已失效，请重新登录后再试';
    }
    if (raw.contains('超时') || lower.contains('timeout') || lower.contains('timed out')) {
      return '网络请求超时，请检查网络后重试';
    }
    return raw.isEmpty ? '设置连接方式失败，请稍后重试' : raw;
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
        _error = _friendlyError((v is Map ? v['error'] : null)?.toString() ?? '');
      });
    } catch (_) {
      setState(() {
        _busy = false;
        _error = '设置连接方式失败，请稍后重试';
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

  Widget _tierCard(Map<String, dynamic> tier) {
    final publicId = (tier['product_public_id'] ?? '').toString();
    final mbps = (tier['bandwidth_mbps'] ?? '').toString();
    final micro = (tier['price_micro_per_minute'] as num?)?.toDouble() ?? 0;
    final price = (micro / 1000000).toStringAsFixed(2);
    return Padding(
      padding: const EdgeInsets.only(top: 8),
      child: QhTierCard(
        name: (tier['name'] ?? '').toString(),
        mbps: mbps,
        priceYuan: price,
        selected: publicId == _selectedPublicId,
        enabled: !_busy,
        onTap: () => setState(() => _selectedPublicId = publicId),
      ),
    );
  }

  Widget _balanceRow() {
    final text = _loadingBalance
        ? '余额查询中…'
        : (_balanceYuan != null
            ? '余额 ¥${_balanceYuan!.toStringAsFixed(2)}${_balanceInsufficient ? '（余额不足）' : ''}'
            : '余额 —');
    return Container(
      margin: const EdgeInsets.only(top: 12),
      padding: const EdgeInsets.fromLTRB(12, 6, 4, 6),
      decoration: BoxDecoration(
        color: qhFieldFill,
        borderRadius: BorderRadius.circular(10),
      ),
      child: Row(
        children: [
          Icon(
            Icons.account_balance_wallet_outlined,
            size: 16,
            color: _balanceInsufficient ? qhDanger : qhSub,
          ),
          const SizedBox(width: 8),
          Expanded(
            child: Text(
              text,
              style: TextStyle(
                fontSize: 13,
                fontWeight: FontWeight.w500,
                color: _balanceInsufficient ? qhDanger : qhInk,
              ),
            ),
          ),
          TextButton(
            style: TextButton.styleFrom(
              foregroundColor: _balanceInsufficient ? qhDanger : qhAccent,
              textStyle: const TextStyle(fontSize: 13, fontWeight: FontWeight.w600),
            ),
            onPressed: _busy ? null : _openRecharge,
            child: Text(_balanceInsufficient ? '去充值' : '充值'),
          ),
        ],
      ),
    );
  }

  Widget _paidSection() {
    if (!_loggedIn) {
      return Padding(
        padding: const EdgeInsets.only(top: 10),
        child: QhErrorBox(message: '请先登录千行远程账号后再使用中继付费'),
      );
    }
    if (_loading) {
      return const Padding(
        padding: EdgeInsets.symmetric(vertical: 18),
        child: Center(
          child: SizedBox(width: 20, height: 20, child: CircularProgressIndicator(strokeWidth: 2)),
        ),
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (_tiers.isEmpty)
          const Padding(
            padding: EdgeInsets.only(top: 12),
            child: Text('暂无可用档位', style: TextStyle(fontSize: 13, color: qhSub)),
          )
        else
          ..._tiers.map(_tierCard),
        _balanceRow(),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final freeSelected = _mode == 'free';
    final paidSelected = _mode == 'paid';
    return Dialog(
      backgroundColor: Colors.white,
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(16)),
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 430),
        child: SingleChildScrollView(
          padding: const EdgeInsets.fromLTRB(20, 20, 20, 14),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              const Text(
                '选择连接方式',
                style: TextStyle(fontSize: 17, fontWeight: FontWeight.w600, color: qhInk),
              ),
              const SizedBox(height: 14),
              QhChoicePair(
                first: QhSelectCard(
                  selected: freeSelected,
                  enabled: !_busy,
                  leading: Icon(Icons.link, size: 20, color: freeSelected ? qhAccent : qhSub),
                  title: '免费 P2P',
                  subtitle: '直连免费',
                  onTap: () => setState(() => _mode = 'free'),
                ),
                second: QhSelectCard(
                  selected: paidSelected,
                  enabled: !_busy && _loggedIn,
                  leading: Icon(Icons.bolt, size: 20, color: paidSelected ? qhAccent : qhSub),
                  title: '中继付费',
                  subtitle: '仅控制端计费',
                  onTap: () => setState(() => _mode = 'paid'),
                ),
              ),
              if (_mode == 'paid') _paidSection(),
              if (_error.isNotEmpty) QhErrorBox(message: _error, margin: const EdgeInsets.only(top: 12)),
              const SizedBox(height: 16),
              Row(
                mainAxisAlignment: MainAxisAlignment.end,
                children: [
                  TextButton(
                    style: TextButton.styleFrom(foregroundColor: qhSub),
                    onPressed: _busy ? null : () => Navigator.of(context).pop(false),
                    child: const Text('取消'),
                  ),
                  const SizedBox(width: 8),
                  SizedBox(
                    height: 40,
                    child: FilledButton(
                      style: FilledButton.styleFrom(
                        backgroundColor: qhAccent,
                        disabledBackgroundColor: qhAccent.withOpacity(0.35),
                        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
                        padding: const EdgeInsets.symmetric(horizontal: 20),
                        textStyle: const TextStyle(fontSize: 14, fontWeight: FontWeight.w600),
                      ),
                      onPressed: _canConfirm ? _confirm : null,
                      child: _busy
                          ? const SizedBox(
                              width: 16,
                              height: 16,
                              child: CircularProgressIndicator(strokeWidth: 2, color: Colors.white),
                            )
                          : const Text('开始连接'),
                    ),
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
