import 'package:flutter/material.dart';
import 'package:flutter_svg/flutter_svg.dart';

/// 千行远程品牌配色与通用小组件（登录页 / 设置页 / 连接弹窗 / 更新弹窗共用）。
const Color qhAccent = Color(0xFF2563EB);
const Color qhAccentSoft = Color(0xFFEFF6FF);
const Color qhInk = Color(0xFF16181B);
const Color qhSub = Color(0xFF6B7280);
const Color qhBorder = Color(0xFFE5E7EB);
const Color qhFieldFill = Color(0xFFF9FAFB);
const Color qhDanger = Color(0xFFDC2626);
const Color qhDangerSoft = Color(0xFFFEF2F2);
const Color qhSuccess = Color(0xFF16A34A);

BoxDecoration qhPageGradient() => const BoxDecoration(
      gradient: LinearGradient(
        begin: Alignment.topLeft,
        end: Alignment.bottomRight,
        colors: [Color(0xFFEAF2FF), Color(0xFFF7F9FC), Color(0xFFFFFFFF)],
        stops: [0.0, 0.55, 1.0],
      ),
    );

String _two(int n) => n.toString().padLeft(2, '0');

/// 本地时间 `yyyy-MM-dd HH:mm`；解析失败时原样返回。
String qhFormatTime(String raw) {
  final s = raw.trim();
  if (s.isEmpty) return s;
  final dt = DateTime.tryParse(s);
  if (dt == null) return s;
  final l = dt.toLocal();
  return '${l.year}-${_two(l.month)}-${_two(l.day)} ${_two(l.hour)}:${_two(l.minute)}';
}

/// 本地日期 `yyyy-MM-dd`（更新弹窗按天提醒用）。
String qhToday() {
  final n = DateTime.now();
  return '${n.year}-${_two(n.month)}-${_two(n.day)}';
}

String qhFormatBytes(dynamic bytes) {
  final n = bytes is num ? bytes.toDouble() : double.tryParse('${bytes ?? ''}') ?? 0;
  if (n <= 0) return '';
  if (n >= 1024 * 1024 * 1024) return '${(n / (1024 * 1024 * 1024)).toStringAsFixed(2)} GB';
  if (n >= 1024 * 1024) return '${(n / (1024 * 1024)).toStringAsFixed(1)} MB';
  if (n >= 1024) return '${(n / 1024).toStringAsFixed(0)} KB';
  return '${n.toStringAsFixed(0)} B';
}

bool qhValidPhone(String phone) => RegExp(r'^1[3-9]\d{9}$').hasMatch(phone.trim());

/// 手机号脱敏：138****1234；邮箱保留首字符与域名。
String qhMaskAccount(String raw) {
  final s = raw.trim();
  if (s.isEmpty) return '';
  if (RegExp(r'^\d{11}$').hasMatch(s)) {
    return '${s.substring(0, 3)}****${s.substring(7)}';
  }
  final at = s.indexOf('@');
  if (at > 0) {
    final head = s.substring(0, at);
    final keep = head.length <= 1 ? head : head.substring(0, 1);
    return '$keep***${s.substring(at)}';
  }
  if (s.length >= 7) {
    return '${s.substring(0, 3)}****${s.substring(s.length - 2)}';
  }
  return s;
}

class QianHangLogo extends StatelessWidget {
  const QianHangLogo({Key? key, this.size = 56}) : super(key: key);

  final double size;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: size,
      height: size,
      padding: EdgeInsets.all(size * 0.1),
      decoration: BoxDecoration(
        color: const Color(0xFFFBFAF8),
        borderRadius: BorderRadius.circular(size * 0.26),
        border: Border.all(color: qhBorder),
        boxShadow: [
          BoxShadow(
            color: qhInk.withOpacity(0.08),
            blurRadius: size * 0.2,
            offset: Offset(0, size * 0.06),
          ),
        ],
      ),
      child: SvgPicture.asset('assets/icon.svg', fit: BoxFit.contain),
    );
  }
}

class QhCard extends StatelessWidget {
  const QhCard({
    Key? key,
    required this.child,
    this.padding = const EdgeInsets.all(20),
    this.margin = EdgeInsets.zero,
  }) : super(key: key);

  final Widget child;
  final EdgeInsetsGeometry padding;
  final EdgeInsetsGeometry margin;

  @override
  Widget build(BuildContext context) {
    return Container(
      margin: margin,
      padding: padding,
      decoration: BoxDecoration(
        color: Colors.white,
        borderRadius: BorderRadius.circular(16),
        border: Border.all(color: qhBorder),
        boxShadow: [
          BoxShadow(
            color: const Color(0xFF0F172A).withOpacity(0.06),
            blurRadius: 24,
            offset: const Offset(0, 8),
          ),
        ],
      ),
      child: child,
    );
  }
}

InputDecoration qhInputDecoration({
  String? hintText,
  String? labelText,
  Widget? prefixIcon,
  Widget? suffixIcon,
}) {
  OutlineInputBorder border(Color color, [double width = 1]) => OutlineInputBorder(
        borderRadius: BorderRadius.circular(10),
        borderSide: BorderSide(color: color, width: width),
      );
  return InputDecoration(
    hintText: hintText,
    labelText: labelText,
    prefixIcon: prefixIcon,
    suffixIcon: suffixIcon,
    isDense: true,
    filled: true,
    fillColor: qhFieldFill,
    hintStyle: const TextStyle(color: Color(0xFF9CA3AF), fontSize: 14),
    labelStyle: const TextStyle(color: qhSub, fontSize: 14),
    contentPadding: const EdgeInsets.symmetric(horizontal: 12, vertical: 14),
    enabledBorder: border(qhBorder),
    focusedBorder: border(qhAccent, 1.5),
    disabledBorder: border(qhBorder),
    errorBorder: border(qhDanger),
    focusedErrorBorder: border(qhDanger, 1.5),
  );
}

/// 内联错误提示（红底圆角条，不弹底层异常）。
class QhErrorBox extends StatelessWidget {
  const QhErrorBox({Key? key, required this.message, this.margin = EdgeInsets.zero}) : super(key: key);

  final String message;
  final EdgeInsetsGeometry margin;

  @override
  Widget build(BuildContext context) {
    if (message.isEmpty) return const SizedBox.shrink();
    return Container(
      margin: margin,
      width: double.infinity,
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
      decoration: BoxDecoration(
        color: qhDangerSoft,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: const Color(0xFFFECACA)),
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Padding(
            padding: EdgeInsets.only(top: 1),
            child: Icon(Icons.error_outline, size: 16, color: qhDanger),
          ),
          const SizedBox(width: 8),
          Expanded(
            child: Text(
              message,
              style: const TextStyle(color: qhDanger, fontSize: 13, height: 1.4),
            ),
          ),
        ],
      ),
    );
  }
}

/// 选择卡片（免费 P2P / 中继付费、档位等），选中高亮。
class QhSelectCard extends StatelessWidget {
  const QhSelectCard({
    Key? key,
    required this.selected,
    required this.onTap,
    required this.title,
    this.subtitle = '',
    this.leading,
    this.trailing,
    this.enabled = true,
    this.dense = false,
  }) : super(key: key);

  final bool selected;
  final VoidCallback? onTap;
  final String title;
  final String subtitle;
  final Widget? leading;
  final Widget? trailing;
  final bool enabled;
  final bool dense;

  @override
  Widget build(BuildContext context) {
    final active = selected && enabled;
    final fg = enabled ? qhInk : const Color(0xFF9CA3AF);
    return Opacity(
      opacity: enabled ? 1 : 0.6,
      child: Material(
        color: active ? qhAccentSoft : Colors.white,
        borderRadius: BorderRadius.circular(12),
        child: InkWell(
          borderRadius: BorderRadius.circular(12),
          onTap: enabled ? onTap : null,
          child: Container(
            padding: EdgeInsets.symmetric(horizontal: 12, vertical: dense ? 10 : 12),
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(12),
              border: Border.all(color: active ? qhAccent : qhBorder, width: active ? 1.5 : 1),
            ),
            child: Row(
              children: [
                if (leading != null) ...[
                  leading!,
                  const SizedBox(width: 10),
                ],
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(
                        title,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          fontSize: 14,
                          fontWeight: FontWeight.w600,
                          color: active ? qhAccent : fg,
                        ),
                      ),
                      if (subtitle.isNotEmpty)
                        Padding(
                          padding: const EdgeInsets.only(top: 2),
                          child: Text(
                            subtitle,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: const TextStyle(fontSize: 12, color: qhSub),
                          ),
                        ),
                    ],
                  ),
                ),
                if (trailing != null) trailing!,
                if (active)
                  const Padding(
                    padding: EdgeInsets.only(left: 4),
                    child: Icon(Icons.check_circle, size: 18, color: qhAccent),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// 中继档位卡片：显示档位名、带宽上限与每分钟单价。
class QhTierCard extends StatelessWidget {
  const QhTierCard({
    Key? key,
    required this.name,
    required this.mbps,
    required this.priceYuan,
    required this.selected,
    required this.onTap,
    this.enabled = true,
  }) : super(key: key);

  final String name;
  final String mbps;
  final String priceYuan;
  final bool selected;
  final VoidCallback? onTap;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final active = selected && enabled;
    return Opacity(
      opacity: enabled ? 1 : 0.6,
      child: Material(
        color: active ? qhAccentSoft : Colors.white,
        borderRadius: BorderRadius.circular(12),
        child: InkWell(
          borderRadius: BorderRadius.circular(12),
          onTap: enabled ? onTap : null,
          child: Container(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(12),
              border: Border.all(color: active ? qhAccent : qhBorder, width: active ? 1.5 : 1),
            ),
            child: Row(
              children: [
                Icon(
                  active ? Icons.radio_button_checked : Icons.radio_button_unchecked,
                  size: 18,
                  color: active ? qhAccent : const Color(0xFF9CA3AF),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: Text(
                    name,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: 14,
                      fontWeight: FontWeight.w600,
                      color: active ? qhAccent : qhInk,
                    ),
                  ),
                ),
                Container(
                  padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
                  decoration: BoxDecoration(
                    color: const Color(0xFFF3F4F6),
                    borderRadius: BorderRadius.circular(999),
                  ),
                  child: Text(
                    mbps.isEmpty ? '带宽上限 —' : '带宽上限 $mbps',
                    style: const TextStyle(fontSize: 11, color: qhSub),
                  ),
                ),
                const SizedBox(width: 10),
                SizedBox(
                  width: 86,
                  child: Text(
                    '¥$priceYuan/分钟',
                    textAlign: TextAlign.right,
                    style: TextStyle(
                      fontSize: 13,
                      fontWeight: FontWeight.w600,
                      color: active ? qhAccent : qhInk,
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
