//! 时刻与时长的解析、格式化工具（时刻统一用“当天零点起的秒数”表示）。

/// 一天的秒数
pub const DAY: u32 = 24 * 3600;

/// 解析 "HH:MM"（允许 24:xx 以上表示次日凌晨）为秒数
pub fn parse_hhmm(s: &str) -> Option<u32> {
    let s = s.trim().replace('：', ":");
    let (h, m) = s.split_once(':')?;
    let h: u32 = h.trim().parse().ok()?;
    let m: u32 = m.trim().parse().ok()?;
    if h > 30 || m >= 60 {
        return None;
    }
    Some(h * 3600 + m * 60)
}

/// 把秒数格式化为 "HH:MM"，超过 24 点时加“次日”前缀
pub fn fmt_hhmm(secs: u32) -> String {
    let mins = (secs + 30) / 60; // 四舍五入到分钟
    let (d, rem) = (mins / (24 * 60), mins % (24 * 60));
    let s = format!("{:02}:{:02}", rem / 60, rem % 60);
    if d > 0 {
        format!("次日{s}")
    } else {
        s
    }
}

/// 把时长格式化为 “1小时05分” / “23分”
pub fn fmt_duration(secs: u32) -> String {
    let mins = (secs + 30) / 60;
    if mins >= 60 {
        format!("{}小时{:02}分", mins / 60, mins % 60)
    } else {
        format!("{mins}分")
    }
}

/// 时长（分钟，保留一位小数）
pub fn minutes(secs: u32) -> f64 {
    secs as f64 / 60.0
}

/// 当前北京时间（UTC+8）的当天秒数。广州地铁使用北京时间，
/// 因此无需依赖操作系统时区设置。
pub fn beijing_now() -> u32 {
    let utc = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    ((utc + 8 * 3600) % DAY as u64) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format() {
        assert_eq!(parse_hhmm("07:30"), Some(27000));
        assert_eq!(parse_hhmm("7：05"), Some(25500));
        assert_eq!(parse_hhmm("7:60"), None);
        assert_eq!(fmt_hhmm(27000), "07:30");
        assert_eq!(fmt_hhmm(DAY + 600), "次日00:10");
        assert_eq!(fmt_duration(65 * 60), "1小时05分");
        assert_eq!(fmt_duration(23 * 60 + 10), "23分");
    }
}
