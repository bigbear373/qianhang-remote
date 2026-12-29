import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:url_launcher/url_launcher_string.dart';

import 'package:flutter_hbb/models/platform_model.dart';

import 'qianhang_ui.dart';

typedef QhLoginSuccess = void Function(Map<String, dynamic> status);

/// 全屏品牌登录页：桌面 / 移动自适应，居中卡片约 400px。
class QianHangLoginPage extends StatelessWidget {
  const QianHangLoginPage({
    Key? key,
    required this.status,
    required this.onLoggedIn,
  }) : super(key: key);

  final Map<String, dynamic> status;
  final QhLoginSuccess onLoggedIn;

  Future<void> _openRegister() async {
    final base = (status['web_base'] ?? '').toString().trim();
    final url = (status['register_url'] ?? '').toString().trim();
    final target = url.isNotEmpty
        ? url
        : (base.isNotEmpty ? '$base/register' : 'https://ai.qianhangdi.com/register');
    try {
      await launchUrlString(target, mode: LaunchMode.externalApplication);
    } catch (_) {}
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      backgroundColor: const Color(0xFFF7F9FC),
      body: Container(
        decoration: qhPageGradient(),
        child: SafeArea(
          child: LayoutBuilder(
            builder: (context, constraints) {
              final minHeight = constraints.maxHeight > 96 ? constraints.maxHeight - 56 : 0.0;
              return SingleChildScrollView(
                padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 28),
                child: ConstrainedBox(
                  constraints: BoxConstraints(minHeight: minHeight),
                  child: Column(
                    mainAxisAlignment: MainAxisAlignment.center,
                    children: [
                      const QianHangLogo(size: 60),
                      const SizedBox(height: 12),
                      const Text(
                        '千行远程',
                        style: TextStyle(
                          fontSize: 24,
                          fontWeight: FontWeight.w700,
                          color: qhInk,
                          letterSpacing: 1,
                        ),
                      ),
                      const SizedBox(height: 24),
                      ConstrainedBox(
                        constraints: const BoxConstraints(maxWidth: 400),
                        child: QhCard(
                          padding: const EdgeInsets.fromLTRB(24, 24, 24, 18),
                          child: QianHangLoginForm(
                            status: status,
                            onSuccess: onLoggedIn,
                            onRegister: _openRegister,
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              );
            },
          ),
        ),
      ),
    );
  }
}

/// 登录表单：默认「账号密码登录」，可切换「验证码登录」，切换保留已填内容。
class QianHangLoginForm extends StatefulWidget {
  const QianHangLoginForm({
    Key? key,
    required this.status,
    required this.onSuccess,
    this.onRegister,
    this.showRegisterLink = true,
  }) : super(key: key);

  final Map<String, dynamic> status;
  final QhLoginSuccess onSuccess;
  final VoidCallback? onRegister;
  final bool showRegisterLink;

  @override
  State<QianHangLoginForm> createState() => _QianHangLoginFormState();
}

class _QianHangLoginFormState extends State<QianHangLoginForm> {
  late String _method;
  bool _obscurePassword = true;
  bool _busy = false;
  String _error = '';

  bool _needCaptcha = false;
  String _captchaId = '';
  String _captchaSvg = '';
  bool _captchaLoading = false;

  int _countdown = 0;
  Timer? _timer;

  final _accountCtrl = TextEditingController();
  final _passwordCtrl = TextEditingController();
  final _captchaCtrl = TextEditingController();
  final _phoneCtrl = TextEditingController();
  final _codeCtrl = TextEditingController();

  @override
  void initState() {
    super.initState();
    final last = (widget.status['last_account'] ?? '').toString().trim();
    final savedMethod = (widget.status['login_method'] ?? '').toString().trim();
    _method = savedMethod == 'sms' ? 'sms' : 'password';
    if (last.isNotEmpty) {
      _accountCtrl.text = last;
      _phoneCtrl.text = last;
    }
    final notice = (widget.status['notice'] ?? '').toString().trim();
    if (notice.isNotEmpty) {
      _error = notice;
    }
  }

  @override
  void dispose() {
    _timer?.cancel();
    _accountCtrl.dispose();
    _passwordCtrl.dispose();
    _captchaCtrl.dispose();
    _phoneCtrl.dispose();
    _codeCtrl.dispose();
    super.dispose();
  }

  void _rememberPref(String key, String value) {
    try {
      bind.qhRemoteSetPref(key: key, value: value).catchError((_) => '');
    } catch (_) {}
  }

  void _setError(String msg) {
    if (mounted) {
      setState(() => _error = msg);
    }
  }

  void _switchMethod(String m) {
    if (_busy || _method == m) return;
    setState(() {
      _method = m;
      _error = '';
    });
    _rememberPref('login_method', m);
  }

  /// 调 FFI 并解析统一 JSON 返回；失败时内联提示并返回 null。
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
        if (v['ok'] == true) return v;
        _setError((v['error'] ?? '操作失败，请稍后重试').toString());
        return null;
      }
      _setError('操作失败，请稍后重试');
    } catch (_) {
      _setError('网络异常，请检查网络后重试');
    } finally {
      if (mounted) {
        setState(() => _busy = false);
      }
    }
    return null;
  }

  Future<void> _loadCaptcha() async {
    if (_captchaLoading) return;
    if (mounted) {
      setState(() => _captchaLoading = true);
    }
    try {
      final raw = await bind.qhRemoteCaptcha();
      final v = jsonDecode(raw);
      if (v is Map<String, dynamic> && v['ok'] == true && mounted) {
        setState(() {
          _captchaId = (v['captcha_id'] ?? '').toString();
          _captchaSvg = (v['svg'] ?? '').toString();
          _captchaCtrl.clear();
        });
      }
    } catch (_) {}
    if (mounted) {
      setState(() => _captchaLoading = false);
    }
  }

  Future<void> _submitPassword() async {
    if (_busy) return;
    final account = _accountCtrl.text.trim();
    final password = _passwordCtrl.text;
    if (account.isEmpty) {
      _setError('请输入手机号或邮箱');
      return;
    }
    if (password.isEmpty) {
      _setError('请输入密码');
      return;
    }
    if (_needCaptcha && _captchaCtrl.text.trim().isEmpty) {
      _setError('请输入图形验证码');
      return;
    }
    final v = await _call(() => bind.qhRemoteLoginPassword(
          account: account,
          password: password,
          captchaId: _needCaptcha ? _captchaId : '',
          captchaCode: _needCaptcha ? _captchaCtrl.text.trim() : '',
        ));
    if (!mounted) return;
    if (v == null) {
      if (_error.contains('验证码')) {
        if (!_needCaptcha) {
          setState(() => _needCaptcha = true);
        }
        await _loadCaptcha();
      } else if (_needCaptcha) {
        await _loadCaptcha();
      }
      return;
    }
    _passwordCtrl.clear();
    _captchaCtrl.clear();
    if (_needCaptcha) {
      setState(() => _needCaptcha = false);
    }
    widget.onSuccess(v);
  }

  Future<void> _sendSms() async {
    if (_busy || _countdown > 0) return;
    final phone = _phoneCtrl.text.trim();
    if (!qhValidPhone(phone)) {
      _setError('请输入正确的 11 位手机号');
      return;
    }
    final v = await _call(() => bind.qhRemoteSendSms(phone: phone));
    if (v == null || !mounted) return;
    _startCountdown();
    ScaffoldMessenger.maybeOf(context)?.showSnackBar(
      const SnackBar(content: Text('验证码已发送，请注意查收')),
    );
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
          _countdown = 0;
          t.cancel();
        }
      });
    });
  }

  Future<void> _submitSms() async {
    if (_busy) return;
    final phone = _phoneCtrl.text.trim();
    if (!qhValidPhone(phone)) {
      _setError('请输入正确的 11 位手机号');
      return;
    }
    final code = _codeCtrl.text.trim();
    if (code.isEmpty) {
      _setError('请输入短信验证码');
      return;
    }
    final v = await _call(() => bind.qhRemoteLoginSms(phone: phone, code: code));
    if (!mounted || v == null) return;
    _codeCtrl.clear();
    widget.onSuccess(v);
  }

  Widget _buildSegmented() {
    Widget item(String value, String label) {
      final selected = _method == value;
      return Expanded(
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: _busy ? null : () => _switchMethod(value),
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 150),
            height: 36,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              color: selected ? Colors.white : Colors.transparent,
              borderRadius: BorderRadius.circular(8),
              boxShadow: selected
                  ? [
                      BoxShadow(
                        color: const Color(0xFF0F172A).withOpacity(0.08),
                        blurRadius: 6,
                        offset: const Offset(0, 1),
                      ),
                    ]
                  : null,
            ),
            child: Text(
              label,
              style: TextStyle(
                fontSize: 14,
                fontWeight: selected ? FontWeight.w600 : FontWeight.w500,
                color: selected ? qhAccent : qhSub,
              ),
            ),
          ),
        ),
      );
    }

    return Container(
      height: 44,
      padding: const EdgeInsets.all(4),
      decoration: BoxDecoration(
        color: const Color(0xFFF3F4F6),
        borderRadius: BorderRadius.circular(10),
      ),
      child: Row(
        children: [
          item('password', '账号密码登录'),
          item('sms', '验证码登录'),
        ],
      ),
    );
  }

  Widget _buildPasswordForm() {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        TextField(
          controller: _accountCtrl,
          enabled: !_busy,
          keyboardType: TextInputType.emailAddress,
          textInputAction: TextInputAction.next,
          autofillHints: const [AutofillHints.username],
          decoration: qhInputDecoration(
            hintText: '手机号 / 邮箱',
            prefixIcon: const Icon(Icons.person_outline, size: 20, color: qhSub),
          ),
        ),
        const SizedBox(height: 12),
        TextField(
          controller: _passwordCtrl,
          enabled: !_busy,
          obscureText: _obscurePassword,
          textInputAction: TextInputAction.done,
          autofillHints: const [AutofillHints.password],
          onSubmitted: (_) => _submitPassword(),
          decoration: qhInputDecoration(
            hintText: '密码',
            prefixIcon: const Icon(Icons.lock_outline, size: 20, color: qhSub),
            suffixIcon: IconButton(
              tooltip: _obscurePassword ? '显示密码' : '隐藏密码',
              icon: Icon(
                _obscurePassword ? Icons.visibility_off_outlined : Icons.visibility_outlined,
                size: 20,
                color: qhSub,
              ),
              onPressed: () => setState(() => _obscurePassword = !_obscurePassword),
            ),
          ),
        ),
        if (_needCaptcha) ...[
          const SizedBox(height: 12),
          Row(
            crossAxisAlignment: CrossAxisAlignment.center,
            children: [
              Expanded(
                child: TextField(
                  controller: _captchaCtrl,
                  enabled: !_busy,
                  textInputAction: TextInputAction.done,
                  onSubmitted: (_) => _submitPassword(),
                  decoration: qhInputDecoration(
                    hintText: '图形验证码',
                    prefixIcon: const Icon(Icons.verified_user_outlined, size: 20, color: qhSub),
                  ),
                ),
              ),
              const SizedBox(width: 10),
              GestureDetector(
                onTap: _captchaLoading ? null : _loadCaptcha,
                child: Container(
                  width: 120,
                  height: 46,
                  alignment: Alignment.center,
                  padding: const EdgeInsets.symmetric(horizontal: 6),
                  decoration: BoxDecoration(
                    color: Colors.white,
                    borderRadius: BorderRadius.circular(10),
                    border: Border.all(color: qhBorder),
                  ),
                  child: _captchaSvg.isNotEmpty
                      ? QhCaptchaSvg(svg: _captchaSvg, width: 108, height: 42)
                      : Icon(Icons.refresh, size: 20, color: _captchaLoading ? qhBorder : qhSub),
                ),
              ),
            ],
          ),
        ],
        if (_error.isNotEmpty) QhErrorBox(message: _error, margin: const EdgeInsets.only(top: 12)),
        const SizedBox(height: 16),
        SizedBox(
          height: 44,
          child: FilledButton(
            style: FilledButton.styleFrom(
              backgroundColor: qhAccent,
              disabledBackgroundColor: qhAccent.withOpacity(0.5),
              shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
              textStyle: const TextStyle(fontSize: 15, fontWeight: FontWeight.w600),
            ),
            onPressed: _busy ? null : _submitPassword,
            child: _busy
                ? const SizedBox(
                    width: 18,
                    height: 18,
                    child: CircularProgressIndicator(strokeWidth: 2, color: Colors.white),
                  )
                : const Text('登录'),
          ),
        ),
      ],
    );
  }

  Widget _buildSmsForm() {
    final canSend = !_busy && _countdown == 0;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        TextField(
          controller: _phoneCtrl,
          enabled: !_busy,
          keyboardType: TextInputType.phone,
          textInputAction: TextInputAction.next,
          maxLength: 11,
          buildCounter: (_,
                  {required int currentLength,
                  required bool isFocused,
                  required int? maxLength}) =>
              null,
          decoration: qhInputDecoration(
            hintText: '手机号',
            prefixIcon: const Icon(Icons.smartphone_outlined, size: 20, color: qhSub),
          ),
        ),
        const SizedBox(height: 12),
        Row(
          children: [
            Expanded(
              child: TextField(
                controller: _codeCtrl,
                enabled: !_busy,
                keyboardType: TextInputType.number,
                textInputAction: TextInputAction.done,
                onSubmitted: (_) => _submitSms(),
                decoration: qhInputDecoration(
                  hintText: '短信验证码',
                  prefixIcon: const Icon(Icons.message_outlined, size: 20, color: qhSub),
                ),
              ),
            ),
            const SizedBox(width: 10),
            SizedBox(
              width: 116,
              height: 46,
              child: OutlinedButton(
                style: OutlinedButton.styleFrom(
                  foregroundColor: qhAccent,
                  side: BorderSide(color: canSend ? qhAccent.withOpacity(0.5) : qhBorder),
                  shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
                  padding: EdgeInsets.zero,
                  textStyle: const TextStyle(fontSize: 13, fontWeight: FontWeight.w500),
                ),
                onPressed: canSend ? _sendSms : null,
                child: Text(_countdown > 0 ? '${_countdown}s 后重发' : '获取验证码'),
              ),
            ),
          ],
        ),
        if (_error.isNotEmpty) QhErrorBox(message: _error, margin: const EdgeInsets.only(top: 12)),
        const SizedBox(height: 16),
        SizedBox(
          height: 44,
          child: FilledButton(
            style: FilledButton.styleFrom(
              backgroundColor: qhAccent,
              disabledBackgroundColor: qhAccent.withOpacity(0.5),
              shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
              textStyle: const TextStyle(fontSize: 15, fontWeight: FontWeight.w600),
            ),
            onPressed: _busy ? null : _submitSms,
            child: _busy
                ? const SizedBox(
                    width: 18,
                    height: 18,
                    child: CircularProgressIndicator(strokeWidth: 2, color: Colors.white),
                  )
                : const Text('登录'),
          ),
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _buildSegmented(),
        const SizedBox(height: 18),
        if (_method == 'sms') _buildSmsForm() else _buildPasswordForm(),
        if (widget.showRegisterLink && widget.onRegister != null)
          Padding(
            padding: const EdgeInsets.only(top: 6),
            child: Row(
              mainAxisAlignment: MainAxisAlignment.center,
              children: [
                const Text('还没有账号？', style: TextStyle(fontSize: 13, color: qhSub)),
                TextButton(
                  style: TextButton.styleFrom(
                    foregroundColor: qhAccent,
                    padding: const EdgeInsets.symmetric(horizontal: 6),
                    minimumSize: const Size(0, 32),
                    tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                    textStyle: const TextStyle(fontSize: 13, fontWeight: FontWeight.w600),
                  ),
                  onPressed: _busy ? null : widget.onRegister,
                  child: const Text('注册'),
                ),
              ],
            ),
          ),
      ],
    );
  }
}
