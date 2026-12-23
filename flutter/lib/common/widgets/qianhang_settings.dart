import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter_svg/flutter_svg.dart';
import 'package:url_launcher/url_launcher_string.dart';

import 'package:flutter_hbb/models/platform_model.dart';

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

  /// 登录闸门模式：只显示账号登录表单（未登录/被下线时占满整页）。
  final bool loginOnly;

  @override
  State<QianHangRemoteSettings> createState() => _QianHangRemoteSettingsState();
}

class _QianHangRemoteSettingsState extends State<QianHangRemoteSettings> {
  Map<String, dynamic> _status = const {};
  List<Map<String, dynamic>> _tiers = [];
  bool _busy = false;
  String _error = '';
  bool _usePassword = false;
  bool _needCaptcha = false;
  String _captchaId = '';
  String _captchaSvg = '';
  int _countdown = 0;
  Timer? _timer;
  String _balance = '';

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

  final _phoneCtrl = TextEditingController();
  final _codeCtrl = TextEditingController();
  final _accountCtrl = TextEditingController();
  final _passwordCtrl = TextEditingController();
  final _captchaCtrl = TextEditingController();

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
  }

  Future<void> _openUrl(String key, String fallback) async {
    final url = (_status[key] ?? '').toString().trim();
    try {
      await launchUrlString(url.isNotEmpty ? url : fallback, mode: LaunchMode.externalApplication);
    } catch (_) {}
  }

  Future<void> _openRegister() =>
      _openUrl('register_url', 'https://ai.qianhangdi.com/register');

  @override
  void dispose() {
    _timer?.cancel();
    _phoneCtrl.dispose();
    _codeCtrl.dispose();
    _accountCtrl.dispose();
    _passwordCtrl.dispose();
    _captchaCtrl.dispose();
    super.dispose();
  }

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
      _showError('操作失败：$e');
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

  Future<void> _sendSms() async {
    final phone = _phoneCtrl.text.trim();
    if (!RegExp(r'^\d{11}$').hasMatch(phone)) {
      _showError('请输入 11 位手机号');
      return;
    }
    final v = await _call(() => bind.qhRemoteSendSms(phone: phone));
    if (v == null) return;
    _startCountdown();
  }

  void _startCountdown() {
    _timer?.cancel();
    if (mounted) {
      setState(() => _countdown = 60);
    }
    _timer = Timer.periodic(const Duration(seconds: 1), (t) {
      if (!mounted) {
        t.cancel();
        return;
      }
      setState(() {
        _countdown -= 1;
        if (_countdown <= 0) {
          t.cancel();
        }
      });
    });
  }

  Future<void> _loginSms() async {
    final phone = _phoneCtrl.text.trim();
    final code = _codeCtrl.text.trim();
    if (phone.isEmpty || code.isEmpty) {
      _showError('请输入手机号和验证码');
      return;
    }
    final v = await _call(() => bind.qhRemoteLoginSms(phone: phone, code: code));
    if (v == null) return;
    _codeCtrl.clear();
    _loadBalance();
    await _loadTiersIfLoggedIn();
  }

  Future<void> _loadCaptcha() async {
    final v = await _call(() => bind.qhRemoteCaptcha());
    if (v == null || !mounted) return;
    setState(() {
      _captchaId = (v['captcha_id'] ?? '').toString();
      _captchaSvg = (v['svg'] ?? '').toString();
      _captchaCtrl.clear();
    });
  }

  Future<void> _loginPassword() async {
    final account = _accountCtrl.text.trim();
    final password = _passwordCtrl.text;
    if (account.isEmpty || password.isEmpty) {
      _showError('请输入账号和密码');
      return;
    }
    final v = await _call(() => bind.qhRemoteLoginPassword(
          account: account,
          password: password,
          captchaId: _needCaptcha ? _captchaId : '',
          captchaCode: _needCaptcha ? _captchaCtrl.text.trim() : '',
        ));
    if (v == null) {
      if (_error.contains('验证码')) {
        if (!_needCaptcha && mounted) {
          setState(() => _needCaptcha = true);
        }
        await _loadCaptcha();
      }
      return;
    }
    _passwordCtrl.clear();
    if (_needCaptcha && mounted) {
      setState(() => _needCaptcha = false);
    }
    _loadBalance();
    await _loadTiersIfLoggedIn();
  }

  Future<void> _logout() async {
    final ok = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('退出登录'),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('取消'),
          ),
          TextButton(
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
        _countdown = 0;
        _timer?.cancel();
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

  Widget _sectionTitle(String text) => Padding(
        padding: const EdgeInsets.only(bottom: 8),
        child: Text(
          text,
          style: const TextStyle(fontSize: 14, fontWeight: FontWeight.w600),
        ),
      );

  Widget _buildAccount() {
    if (_loggedIn) {
      final account = (_status['account'] ?? '').toString();
      final phone = (_status['phone'] ?? '').toString();
      final title = account.isNotEmpty ? account : phone;
      final sub = phone.isNotEmpty && phone != account ? phone : '';
      return Card(
        margin: EdgeInsets.zero,
        child: ListTile(
          leading: const Icon(Icons.person_outline),
          title: Text(title.isEmpty ? '已登录' : title),
          subtitle: sub.isEmpty ? null : Text(sub),
          trailing: TextButton(
            onPressed: _busy ? null : _logout,
            child: const Text('退出登录'),
          ),
        ),
      );
    }
    return Card(
      margin: EdgeInsets.zero,
      child: Padding(
        padding: const EdgeInsets.all(12),
        child: _usePassword ? _passwordForm() : _smsForm(),
      ),
    );
  }

  Widget _smsForm() {
    return Column(
      children: [
        TextField(
          controller: _phoneCtrl,
          keyboardType: TextInputType.phone,
          decoration: const InputDecoration(labelText: '手机号'),
        ),
        const SizedBox(height: 8),
        Row(
          children: [
            Expanded(
              child: TextField(
                controller: _codeCtrl,
                keyboardType: TextInputType.number,
                decoration: const InputDecoration(labelText: '验证码'),
              ),
            ),
            const SizedBox(width: 8),
            TextButton(
              onPressed: (_busy || _countdown > 0) ? null : _sendSms,
              child: Text(_countdown > 0 ? '${_countdown}s' : '获取验证码'),
            ),
          ],
        ),
        const SizedBox(height: 8),
        SizedBox(
          width: double.infinity,
          child: ElevatedButton(
            onPressed: _busy ? null : _loginSms,
            child: const Text('登录'),
          ),
        ),
        Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: [
            TextButton(
              onPressed: _busy ? null : _openRegister,
              child: const Text('注册'),
            ),
            TextButton(
              onPressed: _busy ? null : () => setState(() => _usePassword = true),
              child: const Text('账号密码登录'),
            ),
          ],
        ),
      ],
    );
  }

  Widget _passwordForm() {
    return Column(
      children: [
        TextField(
          controller: _accountCtrl,
          decoration: const InputDecoration(labelText: '手机号/邮箱'),
        ),
        const SizedBox(height: 8),
        TextField(
          controller: _passwordCtrl,
          obscureText: true,
          decoration: const InputDecoration(labelText: '密码'),
        ),
        if (_needCaptcha) ...[
          const SizedBox(height: 8),
          Row(
            children: [
              Expanded(
                child: TextField(
                  controller: _captchaCtrl,
                  decoration: const InputDecoration(labelText: '图形验证码'),
                ),
              ),
              if (_captchaSvg.isNotEmpty) ...[
                const SizedBox(width: 8),
                GestureDetector(
                  onTap: _busy ? null : _loadCaptcha,
                  child: SvgPicture.string(
                    _captchaSvg,
                    width: 120,
                    height: 44,
                  ),
                ),
              ],
            ],
          ),
        ],
        const SizedBox(height: 8),
        SizedBox(
          width: double.infinity,
          child: ElevatedButton(
            onPressed: _busy ? null : _loginPassword,
            child: const Text('登录'),
          ),
        ),
        Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: [
            TextButton(
              onPressed: _busy ? null : _openRegister,
              child: const Text('注册'),
            ),
            TextButton(
              onPressed: _busy ? null : () => setState(() => _usePassword = false),
              child: const Text('短信验证码登录'),
            ),
          ],
        ),
      ],
    );
  }

  Widget _tierTile(Map<String, dynamic> tier) {
    final publicId = (tier['product_public_id'] ?? '').toString();
    final selected = (_status['product_public_id'] ?? '').toString();
    final name = (tier['name'] ?? '').toString();
    final mbps = tier['bandwidth_mbps'];
    final micro = (tier['price_micro_per_minute'] as num?)?.toDouble() ?? 0;
    final price = (micro / 1000000).toStringAsFixed(2);
    return RadioListTile<String>(
      value: publicId,
      groupValue: selected,
      onChanged: _busy ? null : (v) => _setPaid(tier),
      title: Text('$name · ${mbps}M · ¥$price/分钟'),
      contentPadding: const EdgeInsets.only(left: 16),
    );
  }

  Widget _buildMode() {
    return Card(
      margin: EdgeInsets.zero,
      child: Column(
        children: [
          RadioListTile<String>(
            value: 'free',
            groupValue: _mode,
            onChanged: _busy
                ? null
                : (v) {
                    if (v == 'free' && _mode != 'free') {
                      _setFree();
                    }
                  },
            title: const Text('免费 P2P'),
            subtitle: const Text('直连免费'),
            contentPadding: EdgeInsets.zero,
          ),
          RadioListTile<String>(
            value: 'paid',
            groupValue: _mode,
            onChanged: _busy
                ? null
                : (v) {
                    if (v == 'paid' && _mode != 'paid') {
                      _selectPaid();
                    }
                  },
            title: const Text('中继付费'),
            subtitle: const Text('仅控制端计费'),
            contentPadding: EdgeInsets.zero,
          ),
          if (_mode == 'paid') ...[
            ..._tiers.map(_tierTile),
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 0, 12, 8),
              child: Row(
                children: [
                  Expanded(
                    child: Text(_balance.isNotEmpty ? '余额 ¥$_balance' : '余额 —'),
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
          ],
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final version = (_status['version'] ?? '').toString();
    if (widget.loginOnly) {
      return Center(
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 420),
          child: ListView(
            padding: const EdgeInsets.all(24),
            children: [
              if (_error.isNotEmpty)
                Padding(
                  padding: const EdgeInsets.only(bottom: 8),
                  child: Text(
                    _error,
                    style: TextStyle(color: Theme.of(context).colorScheme.error),
                  ),
                ),
              _buildAccount(),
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
            if (_error.isNotEmpty)
              Padding(
                padding: const EdgeInsets.only(bottom: 8),
                child: Text(
                  _error,
                  style: TextStyle(color: Theme.of(context).colorScheme.error),
                ),
              ),
            _sectionTitle('账号'),
            _buildAccount(),
            const SizedBox(height: 16),
            _sectionTitle('连接通道'),
            _buildMode(),
            Align(
              alignment: Alignment.centerRight,
              child: TextButton(
                onPressed: _busy
                    ? null
                    : () => _openUrl('consumption_url', 'https://ai.qianhangdi.com/consumption'),
                child: const Text('查看计费'),
              ),
            ),
            const SizedBox(height: 16),
            ListTile(
              dense: true,
              contentPadding: EdgeInsets.zero,
              title: const Text('版本'),
              trailing: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  if (version.isNotEmpty) Text(version),
                  const SizedBox(width: 8),
                  TextButton(
                    onPressed: _checkingUpdate ? null : _checkUpdate,
                    child: Text(_checkingUpdate ? '检查中…' : '检查更新'),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}
