import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:url_launcher/url_launcher_string.dart';

import 'package:flutter_hbb/models/platform_model.dart';

import 'qianhang_login.dart';
import 'qianhang_ui.dart';
import 'qianhang_update.dart';

/// 移动端设置入口页面（macOS 桌面设置页直接内嵌 [QianHangRemoteSettings]）。
class QianHangRemotePage extends StatelessWidget {
  const QianHangRemotePage({Key? key}) : super(key: key);

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: const Text('千行远程')),
      body: const QianHangRemoteSettings(),
    );
  }
}

/// 独立模式（无桌面宿主端）：账号登录、通道模式与档位选择。
class QianHangRemoteSettings extends StatefulWidget {
  const QianHangRemoteSettings({Key? key, this.loginOnly = false}) : super(key: key);

  /// 登录闸门模式：只显示账号登录表单。
  final bool loginOnly;

  @override
  State<QianHangRemoteSettings> createState() => _QianHangRemoteSettingsState();
}

class _QianHangRemoteSettingsState extends State<QianHangRemoteSettings> {
  Map<String, dynamic> _status = const {};
  List<Map<String, dynamic>> _tiers = [];
  bool _busy = false;
  String _error = '';
  String _balance = '';
  bool _loadingBalance = false;

  bool _checkingUpdate = false;

  Future<void> _checkUpdate() async {
    setState(() => _checkingUpdate = true);
    final res = await qhCheckRemoteUpdate();
    if (!mounted) return;
    setState(() => _checkingUpdate = false);
    if (res['ok'] != true) {
      ScaffoldMessenger.maybeOf(context)?.showSnackBar(
        SnackBar(content: Text((res['error'] ?? '检查更新失败').toString())),
      );
      return;
    }
    if (res['has_update'] == true) {
      await showQianHangUpdateDialog(context, res);
    } else {
      ScaffoldMessenger.maybeOf(context)?.showSnackBar(
        const SnackBar(content: Text('当前已是最新版本')),
      );
    }
  }

  @override
  void initState() {
    super.initState();
    _reloadStatus();
    _loadTiersIfLoggedIn();
    if (_loggedIn) {
      _loadBalance();
    }
  }

  Future<void> _loadBalance() async {
    if (!_loggedIn) return;
    if (mounted) {
      setState(() => _loadingBalance = true);
    }
    try {
      final raw = await bind.qhRemoteBalance();
      final v = jsonDecode(raw);
      if (v is Map<String, dynamic> && v['ok'] == true) {
        double parse(dynamic x) => double.tryParse(x?.toString() ?? '') ?? 0;
        final available = parse(v['balance']) + parse(v['gift_balance']) - parse(v['frozen']);
        if (mounted) {
          setState(() => _balance = available.toStringAsFixed(2));
        }
      }
    } catch (_) {}
    if (mounted) {
      setState(() => _loadingBalance = false);
    }
  }

  Future<void> _openUrl(String key, String fallback) async {
    final url = (_status[key] ?? '').toString().trim();
    try {
      await launchUrlString(url.isNotEmpty ? url : fallback, mode: LaunchMode.externalApplication);
    } catch (_) {}
  }

  Future<void> _openRegister() =>
      _openUrl('register_url', 'https://ai.qianhangdi.com/register');

  bool get _loggedIn => _status['logged_in'] == true;
  String get _mode => (_status['mode'] ?? 'free').toString();

  void _reloadStatus() {
    try {
      final v = jsonDecode(bind.qhRemoteStatus());
      if (v is Map<String, dynamic>) {
        _status = v;
      }
    } catch (_) {}
  }

  Future<void> _loadTiersIfLoggedIn() async {
    if (_loggedIn) {
      await _fetchTiers();
    }
  }

  Future<void> _fetchTiers() async {
    final v = await _call(() => bind.qhRemoteTiers());
    if (v != null) {
      _apply(v);
    }
  }

  /// 调 FFI 并解析统一 JSON 返回；失败时展示错误并返回 null。
  Future<Map<String, dynamic>?> _call(Future<String> Function() fn) async {
    if (_busy) return null;
    setState(() {
      _busy = true;
      _error = '';
    });
    try {
      final raw = await fn();
      final v = jsonDecode(raw);
      if (v is Map<String, dynamic>) {
        if (v['ok'] == true) {
          _apply(v);
          return v;
        }
        _showError((v['error'] ?? '操作失败').toString());
        return null;
      }
      _showError('操作失败');
    } catch (e) {
      _showError('操作失败，请稍后重试');
    } finally {
      if (mounted) {
        setState(() => _busy = false);
      }
    }
    return null;
  }

  void _apply(Map<String, dynamic> v) {
    if (!mounted) return;
    setState(() {
      if (v.containsKey('logged_in')) {
        _status = v;
      }
      if (v['items'] is List) {
        _tiers = (v['items'] as List)
            .whereType<Map>()
            .map((e) => Map<String, dynamic>.from(e))
            .toList();
      }
    });
  }

  void _showError(String msg) {
    if (mounted) {
      setState(() => _error = msg);
    }
  }

  Future<void> _onLoginSuccess(Map<String, dynamic> v) async {
    _error = '';
    _apply(v);
    await _loadTiersIfLoggedIn();
    _loadBalance();
  }

  Future<void> _logout() async {
    final ok = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('退出登录'),
        content: const Text('退出后需要重新登录才能继续使用千行远程。'),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('取消'),
          ),
          TextButton(
            style: TextButton.styleFrom(foregroundColor: qhDanger),
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('退出'),
          ),
        ],
      ),
    );
    if (ok != true) return;
    final v = await _call(() => bind.qhRemoteLogout());
    if (v != null && mounted) {
      setState(() {
        _tiers = [];
        _balance = '';
      });
    }
  }

  Future<void> _setFree() async {
    await _call(() => bind.qhRemoteSetMode(
          mode: 'free',
          productId: 0,
          productPublicId: '',
          tierName: '',
          maxMinutes: 0,
        ));
  }

  Future<void> _setPaid(Map<String, dynamic> tier) async {
    final publicId = (tier['product_public_id'] ?? '').toString();
    final productId = (tier['product_id'] as num?)?.toInt() ?? 0;
    final name = (tier['name'] ?? '').toString();
    final maxMinutes = (tier['max_minutes_default'] as num?)?.toInt() ?? 60;
    if (productId <= 0 || !publicId.startsWith('pa_')) {
      _showError('该档位未绑定商品');
      return;
    }
    await _call(() => bind.qhRemoteSetMode(
          mode: 'paid',
          productId: productId,
          productPublicId: publicId,
          tierName: name,
          maxMinutes: maxMinutes,
        ));
    _loadBalance();
  }

  Future<void> _selectPaid() async {
    if (!_loggedIn) {
      _showError('请先登录千行账号');
      return;
    }
    if (_tiers.isEmpty) {
      await _fetchTiers();
    }
    if (_tiers.isEmpty) {
      _showError('暂无可用档位');
      return;
    }
    final saved = (_status['product_public_id'] ?? '').toString();
    var tier = _tiers.first;
    if (saved.isNotEmpty) {
      for (final t in _tiers) {
        if ((t['product_public_id'] ?? '').toString() == saved) {
          tier = t;
          break;
        }
      }
    }
    await _setPaid(tier);
  }

  String _tierPrice(Map<String, dynamic> tier) {
    final micro = (tier['price_micro_per_minute'] as num?)?.toDouble() ?? 0;
    return (micro / 1000000).toStringAsFixed(2);
  }

  Widget _tierCard(Map<String, dynamic> tier) {
    final publicId = (tier['product_public_id'] ?? '').toString();
    final selected = (_status['product_public_id'] ?? '').toString() == publicId;
    final mbps = (tier['bandwidth_mbps'] ?? '').toString();
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: QhTierCard(
        name: (tier['name'] ?? '').toString(),
        mbps: mbps,
        priceYuan: _tierPrice(tier),
        selected: selected,
        enabled: !_busy,
        onTap: () => _setPaid(tier),
      ),
    );
  }

  Widget _accountCard() {
    final account = (_status['account'] ?? '').toString().trim();
    final phone = (_status['phone'] ?? '').toString().trim();
    final title = account.isNotEmpty ? account : (phone.isNotEmpty ? phone : '已登录');
    final subRaw = phone.isNotEmpty && phone != account ? phone : account;
    final sub = qhMaskAccount(subRaw);
    final initial = title.isNotEmpty ? title.substring(0, 1) : '千';
    return QhCard(
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
      child: Row(
        children: [
          Container(
            width: 44,
            height: 44,
            alignment: Alignment.center,
            decoration: const BoxDecoration(color: qhAccent, shape: BoxShape.circle),
            child: Text(
              initial,
              style: const TextStyle(color: Colors.white, fontSize: 18, fontWeight: FontWeight.w600),
            ),
          ),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(fontSize: 15, fontWeight: FontWeight.w600, color: qhInk),
                ),
                if (sub.isNotEmpty)
                  Padding(
                    padding: const EdgeInsets.only(top: 2),
                    child: Text(sub, style: const TextStyle(fontSize: 12, color: qhSub)),
                  ),
              ],
            ),
          ),
          TextButton(
            style: TextButton.styleFrom(foregroundColor: qhSub),
            onPressed: _busy ? null : _logout,
            child: const Text('退出登录'),
          ),
        ],
      ),
    );
  }

  Widget _modeBadge() {
    final tierName = (_status['tier_name'] ?? '').toString();
    final paid = _mode == 'paid';
    final label = paid ? (tierName.isNotEmpty ? '当前：中继付费 · $tierName' : '当前：中继付费') : '当前：免费 P2P';
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
      decoration: BoxDecoration(
        color: paid ? qhAccentSoft : const Color(0xFFF3F4F6),
        borderRadius: BorderRadius.circular(999),
      ),
      child: Text(
        label,
        style: TextStyle(
          fontSize: 12,
          fontWeight: FontWeight.w600,
          color: paid ? qhAccent : qhSub,
        ),
      ),
    );
  }

  Widget _buildModeCard() {
    final insufficient = _balance.isNotEmpty && (double.tryParse(_balance) ?? 0) <= 0;
    return QhCard(
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              const Text(
                '连接通道',
                style: TextStyle(fontSize: 14, fontWeight: FontWeight.w600, color: qhInk),
              ),
              const Spacer(),
              _modeBadge(),
            ],
          ),
          const SizedBox(height: 12),
          Row(
            children: [
              Expanded(
                child: QhSelectCard(
                  selected: _mode == 'free',
                  enabled: !_busy,
                  leading: Icon(Icons.link, size: 18, color: _mode == 'free' ? qhAccent : qhSub),
                  title: '免费 P2P',
                  subtitle: '直连免费',
                  onTap: () {
                    if (_mode != 'free') _setFree();
                  },
                ),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: QhSelectCard(
                  selected: _mode == 'paid',
                  enabled: !_busy,
                  leading: Icon(Icons.bolt, size: 18, color: _mode == 'paid' ? qhAccent : qhSub),
                  title: '中继付费',
                  subtitle: '仅控制端计费',
                  onTap: () {
                    if (_mode != 'paid') _selectPaid();
                  },
                ),
              ),
            ],
          ),
          if (_mode == 'paid') ...[
            const SizedBox(height: 12),
            ..._tiers.map(_tierCard),
            if (_tiers.isEmpty)
              const Padding(
                padding: EdgeInsets.symmetric(vertical: 6),
                child: Text('暂无可用档位', style: TextStyle(fontSize: 13, color: qhSub)),
              ),
            Container(
              margin: const EdgeInsets.only(top: 2),
              padding: const EdgeInsets.fromLTRB(12, 8, 4, 8),
              decoration: BoxDecoration(
                color: qhFieldFill,
                borderRadius: BorderRadius.circular(10),
              ),
              child: Row(
                children: [
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        const Text('账户余额', style: TextStyle(fontSize: 11, color: qhSub)),
                        const SizedBox(height: 2),
                        Text(
                          _loadingBalance && _balance.isEmpty
                              ? '—'
                              : (_balance.isNotEmpty
                                  ? '¥$_balance${insufficient ? '（余额不足）' : ''}'
                                  : '—'),
                          style: TextStyle(
                            fontSize: 15,
                            fontWeight: FontWeight.w600,
                            color: insufficient ? qhDanger : qhInk,
                          ),
                        ),
                      ],
                    ),
                  ),
                  TextButton(
                    onPressed: _busy
                        ? null
                        : () => _openUrl('recharge_url', 'https://ai.qianhangdi.com/recharge'),
                    child: const Text('去充值'),
                  ),
                ],
              ),
            ),
            Align(
              alignment: Alignment.centerRight,
              child: TextButton.icon(
                onPressed: _busy
                    ? null
                    : () => _openUrl('consumption_url', 'https://ai.qianhangdi.com/consumption'),
                icon: const Icon(Icons.receipt_long_outlined, size: 16),
                label: const Text('查看计费'),
              ),
            ),
          ],
        ],
      ),
    );
  }

  Widget _buildVersionCard() {
    final version = (_status['version'] ?? '').toString();
    return QhCard(
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 10),
      child: Row(
        children: [
          const Icon(Icons.system_update_alt, size: 20, color: qhSub),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const Text('版本', style: TextStyle(fontSize: 14, fontWeight: FontWeight.w600, color: qhInk)),
                Padding(
                  padding: const EdgeInsets.only(top: 2),
                  child: Text(
                    version.isNotEmpty ? 'v$version' : '—',
                    style: const TextStyle(fontSize: 12, color: qhSub),
                  ),
                ),
              ],
            ),
          ),
          TextButton(
            onPressed: (_checkingUpdate || _busy) ? null : _checkUpdate,
            child: Text(_checkingUpdate ? '检查中…' : '检查更新'),
          ),
        ],
      ),
    );
  }

  Widget _sectionTitle(String text) => Padding(
        padding: const EdgeInsets.only(left: 4, bottom: 8),
        child: Text(
          text,
          style: const TextStyle(fontSize: 13, fontWeight: FontWeight.w600, color: qhSub),
        ),
      );

  Widget _loginCard() {
    return QhCard(
      padding: const EdgeInsets.all(20),
      child: QianHangLoginForm(
        status: _status,
        onSuccess: _onLoginSuccess,
        onRegister: _openRegister,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    if (widget.loginOnly || !_loggedIn) {
      return Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 420),
          child: ListView(
            shrinkWrap: true,
            padding: const EdgeInsets.all(24),
            children: [
              if (_error.isNotEmpty) QhErrorBox(message: _error, margin: const EdgeInsets.only(bottom: 12)),
              _loginCard(),
            ],
          ),
        ),
      );
    }
    return Center(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 720),
        child: ListView(
          padding: const EdgeInsets.all(16),
          children: [
            if (_error.isNotEmpty) QhErrorBox(message: _error, margin: const EdgeInsets.only(bottom: 12)),
            _sectionTitle('账号'),
            _accountCard(),
            const SizedBox(height: 16),
            _buildModeCard(),
            const SizedBox(height: 16),
            _sectionTitle('版本'),
            _buildVersionCard(),
            const SizedBox(height: 16),
          ],
        ),
      ),
    );
  }
}
