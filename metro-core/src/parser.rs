//! 路网数据文件（`.metro`）解析器 —— 手写，不依赖 serde/json 等库。
//!
//! 文件由若干节组成：`[meta]`、`[station]`、`[route]`（可重复）、`[transfer]`。
//! 解析器会做完整校验，出错时给出 **行号 + 原因**，例如：
//! `第 57 行：区间“坑口 → 芳村”与上一区间不首尾相接（应从“花地湾”开始）`。

use crate::clock::parse_hhmm;
use crate::dsu::Dsu;
use crate::model::{LabelSide, Network, Route, Station};
use std::collections::HashMap;
use std::fmt;

/// 解析错误：行号 + 说明
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub msg: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "{}", self.msg)
        } else {
            write!(f, "第 {} 行：{}", self.line, self.msg)
        }
    }
}

impl std::error::Error for ParseError {}

fn err<T>(line: usize, msg: impl Into<String>) -> Result<T, ParseError> {
    Err(ParseError { line, msg: msg.into() })
}

/// 去掉注释：行首的 `#`，或“空白 + # + 空白/行尾”之后的内容。
/// 这样颜色值 `#F3D03E` 不会被误当成注释。
fn strip_comment(line: &str) -> &str {
    let t = line.trim();
    if t.starts_with('#') || t.starts_with("//") {
        return "";
    }
    let bytes = line.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'#' && i > 0 && bytes[i - 1].is_ascii_whitespace() {
            let next = bytes.get(i + 1);
            if next.is_none() || next.is_some_and(|c| c.is_ascii_whitespace()) {
                return line[..i].trim();
            }
        }
    }
    t
}

/// 解析 "#RRGGBB" 或 "RRGGBB"
fn parse_color(s: &str) -> Option<[u8; 3]> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// 分钟（可带小数）→ 秒
fn minutes_to_s(s: &str) -> Option<u32> {
    let m: f64 = s.trim().parse().ok()?;
    if !(0.0..=600.0).contains(&m) {
        return None;
    }
    Some((m * 60.0).round() as u32)
}

/// 线路的中间解析结果
struct RouteDraft {
    line: usize,
    code: String,
    name: String,
    color: [u8; 3],
    speed: f64,
    dwell_s: u32,
    headway: (u32, u32),
    service: (u32, u32),
    /// (起站, 终站, 米, 行号)
    segs: Vec<(usize, usize, u32, usize)>,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Section {
    None,
    Meta,
    Station,
    Route,
    Transfer,
}

/// 解析整个数据文件文本，建立 [`Network`]
pub fn parse_network(text: &str) -> Result<Network, ParseError> {
    let mut name = String::from("未命名路网");
    let mut default_transfer_s = 180;
    let mut entry_s = 90;
    let mut exit_s = 60;
    let mut peaks: Vec<(u32, u32)> = Vec::new();
    let mut stations: Vec<Station> = Vec::new();
    let mut name_index: HashMap<String, usize> = HashMap::new();
    let mut drafts: Vec<RouteDraft> = Vec::new();
    // (行号, 车站, 线路代码A, 线路代码B, 秒)
    let mut transfer_lines: Vec<(usize, usize, String, String, u32)> = Vec::new();
    let mut section = Section::None;

    for (i, raw) in text.lines().enumerate() {
        let ln = i + 1;
        let raw = raw.trim_start_matches('\u{feff}');
        let line = strip_comment(raw);
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = match &line[1..line.len() - 1].trim().to_ascii_lowercase()[..] {
                "meta" => Section::Meta,
                "station" | "stations" => Section::Station,
                "route" | "line" => {
                    drafts.push(RouteDraft {
                        line: ln,
                        code: String::new(),
                        name: String::new(),
                        color: [128, 128, 128],
                        speed: 35.0,
                        dwell_s: 30,
                        headway: (240, 420),
                        service: (6 * 3600, 23 * 3600),
                        segs: Vec::new(),
                    });
                    Section::Route
                }
                "transfer" | "transfers" => Section::Transfer,
                other => return err(ln, format!("未知的节名 [{other}]")),
            };
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        match section {
            Section::None => return err(ln, "内容出现在任何节（如 [station]）之前"),
            Section::Meta => {
                let Some((k, v)) = line.split_once('=') else {
                    return err(ln, "[meta] 中应为“键 = 值”格式");
                };
                let (k, v) = (k.trim(), v.trim());
                match k {
                    "name" => name = v.to_string(),
                    "transfer_walk" => {
                        default_transfer_s = minutes_to_s(v).ok_or(ParseError {
                            line: ln,
                            msg: format!("无效的换乘时间“{v}”"),
                        })?
                    }
                    "entry_walk" => {
                        entry_s = minutes_to_s(v).ok_or(ParseError { line: ln, msg: format!("无效的进站时间“{v}”") })?
                    }
                    "exit_walk" => {
                        exit_s = minutes_to_s(v).ok_or(ParseError { line: ln, msg: format!("无效的出站时间“{v}”") })?
                    }
                    "peak" => {
                        for part in v.split([',', '，']) {
                            let part = part.trim();
                            if part.is_empty() {
                                continue;
                            }
                            let Some((a, b)) = part.split_once('-') else {
                                return err(ln, format!("高峰时段“{part}”应形如 07:30-09:30"));
                            };
                            match (parse_hhmm(a), parse_hhmm(b)) {
                                (Some(a), Some(b)) if a < b => peaks.push((a, b)),
                                _ => return err(ln, format!("无效的高峰时段“{part}”")),
                            }
                        }
                    }
                    _ => return err(ln, format!("[meta] 中未知的键“{k}”")),
                }
            }
            Section::Station => {
                // 站名 拼音... x y [方位]
                if tokens.len() < 3 {
                    return err(ln, "车站行格式应为：站名 拼音 x y [方位]");
                }
                let mut end = tokens.len();
                let side = match LabelSide::parse(tokens[end - 1]) {
                    Some(s) => {
                        end -= 1;
                        s
                    }
                    None => LabelSide::E,
                };
                if end < 3 {
                    return err(ln, "车站行缺少坐标");
                }
                let (Ok(x), Ok(y)) = (tokens[end - 2].parse::<f32>(), tokens[end - 1].parse::<f32>()) else {
                    return err(ln, format!("坐标“{} {}”不是数字", tokens[end - 2], tokens[end - 1]));
                };
                let sname = tokens[0].to_string();
                if name_index.contains_key(&sname) {
                    return err(ln, format!("车站“{sname}”重复定义"));
                }
                let syll: Vec<String> = tokens[1..end - 2].iter().map(|s| s.to_ascii_lowercase()).collect();
                let id = stations.len();
                name_index.insert(sname.clone(), id);
                stations.push(Station {
                    id,
                    name: sname,
                    pinyin: syll.join(" "),
                    pinyin_compact: syll.concat(),
                    initials: syll.iter().filter_map(|s| s.chars().next()).collect(),
                    x,
                    y,
                    label: side,
                    routes: Vec::new(),
                });
            }
            Section::Route => {
                let d = drafts.last_mut().expect("进入 [route] 时已创建草稿");
                if let Some((k, v)) = line.split_once('=') {
                    let (k, v) = (k.trim(), v.trim());
                    let nums: Vec<&str> = v.split_whitespace().collect();
                    match k {
                        "code" => d.code = v.to_string(),
                        "name" => d.name = v.to_string(),
                        "color" => {
                            d.color = parse_color(v).ok_or(ParseError { line: ln, msg: format!("无效颜色“{v}”") })?
                        }
                        "speed" => match v.parse::<f64>() {
                            Ok(s) if s > 1.0 && s < 300.0 => d.speed = s,
                            _ => return err(ln, format!("无效速度“{v}”")),
                        },
                        "dwell" => {
                            d.dwell_s = minutes_to_s(v).ok_or(ParseError { line: ln, msg: format!("无效停站时间“{v}”") })?
                        }
                        "headway" => {
                            let parsed: Option<Vec<u32>> = nums.iter().map(|x| minutes_to_s(x)).collect();
                            match parsed.as_deref() {
                                Some([p, o]) if *p > 0 && *o > 0 => d.headway = (*p, *o),
                                Some([p]) if *p > 0 => d.headway = (*p, *p),
                                _ => return err(ln, "headway 应为“高峰间隔 平峰间隔”（分钟）"),
                            }
                        }
                        "service" => match nums.as_slice() {
                            [a, b] => match (parse_hhmm(a), parse_hhmm(b)) {
                                (Some(a), Some(b)) if a < b => d.service = (a, b),
                                _ => return err(ln, "service 应为“首班 末班”，如 06:00 23:00"),
                            },
                            _ => return err(ln, "service 应为“首班 末班”，如 06:00 23:00"),
                        },
                        _ => return err(ln, format!("[route] 中未知的键“{k}”")),
                    }
                } else {
                    if tokens.len() != 3 {
                        return err(ln, "区间行格式应为：起站 终站 距离(km)");
                    }
                    let a = *name_index.get(tokens[0]).ok_or(ParseError {
                        line: ln,
                        msg: format!("未定义的车站“{}”（请先在 [station] 中定义）", tokens[0]),
                    })?;
                    let b = *name_index.get(tokens[1]).ok_or(ParseError {
                        line: ln,
                        msg: format!("未定义的车站“{}”（请先在 [station] 中定义）", tokens[1]),
                    })?;
                    let km: f64 = match tokens[2].parse() {
                        Ok(k) if k > 0.0 && k < 100.0 => k,
                        _ => return err(ln, format!("无效的区间距离“{}”", tokens[2])),
                    };
                    if a == b {
                        return err(ln, "区间起站与终站相同");
                    }
                    if let Some(&(_, prev_b, _, _)) = d.segs.last() {
                        if prev_b != a {
                            return err(
                                ln,
                                format!(
                                    "区间“{} → {}”与上一区间不首尾相接（应从“{}”开始）",
                                    tokens[0], tokens[1], stations[prev_b].name
                                ),
                            );
                        }
                    }
                    d.segs.push((a, b, (km * 1000.0).round() as u32, ln));
                }
            }
            Section::Transfer => {
                if tokens.len() != 4 {
                    return err(ln, "换乘行格式应为：车站 线路A 线路B 分钟");
                }
                let s = *name_index
                    .get(tokens[0])
                    .ok_or(ParseError { line: ln, msg: format!("未定义的车站“{}”", tokens[0]) })?;
                let secs = minutes_to_s(tokens[3]).ok_or(ParseError {
                    line: ln,
                    msg: format!("无效的换乘时间“{}”", tokens[3]),
                })?;
                transfer_lines.push((ln, s, tokens[1].to_string(), tokens[2].to_string(), secs));
            }
        }
    }

    // ---------- 线路成形与校验 ----------
    if stations.is_empty() {
        return err(0, "数据文件中没有任何车站");
    }
    let mut routes: Vec<Route> = Vec::new();
    let mut code_index: HashMap<String, usize> = HashMap::new();
    for d in drafts {
        if d.code.is_empty() {
            return err(d.line, "线路缺少 code");
        }
        if code_index.contains_key(&d.code) {
            return err(d.line, format!("线路代码“{}”重复", d.code));
        }
        if d.segs.is_empty() {
            return err(d.line, format!("线路“{}”没有任何区间", d.code));
        }
        let mut seq = vec![d.segs[0].0];
        let mut seg_m = Vec::new();
        for &(_, b, m, ln) in &d.segs {
            if seq.contains(&b) {
                return err(ln, format!("线路“{}”中车站“{}”重复出现（成环）", d.code, stations[b].name));
            }
            seq.push(b);
            seg_m.push(m);
        }
        let ride_s = seg_m
            .iter()
            .map(|&m| (m as f64 / 1000.0 / d.speed * 3600.0).round() as u32 + d.dwell_s)
            .collect();
        let id = routes.len();
        code_index.insert(d.code.clone(), id);
        routes.push(Route {
            id,
            name: if d.name.is_empty() { format!("{}号线", d.code) } else { d.name },
            code: d.code,
            color: d.color,
            speed_kmh: d.speed,
            dwell_s: d.dwell_s,
            headway_peak_s: d.headway.0,
            headway_off_s: d.headway.1,
            first_s: d.service.0,
            last_s: d.service.1,
            stations: seq,
            seg_m,
            ride_s,
        });
    }
    if routes.is_empty() {
        return err(0, "数据文件中没有任何线路");
    }
    for r in &routes {
        for (idx, &s) in r.stations.iter().enumerate() {
            stations[s].routes.push((r.id, idx));
        }
    }

    // ---------- 换乘配置 ----------
    let mut transfer_s = HashMap::new();
    for (ln, s, ca, cb, secs) in transfer_lines {
        let ra = *code_index.get(&ca).ok_or(ParseError { line: ln, msg: format!("未知线路代码“{ca}”") })?;
        let rb = *code_index.get(&cb).ok_or(ParseError { line: ln, msg: format!("未知线路代码“{cb}”") })?;
        let serves = |r: usize| stations[s].routes.iter().any(|&(x, _)| x == r);
        if !serves(ra) || !serves(rb) {
            return err(ln, format!("车站“{}”并不同时位于线路 {ca} 与 {cb} 上", stations[s].name));
        }
        transfer_s.insert((s, ra, rb), secs);
        transfer_s.insert((s, rb, ra), secs);
    }

    // ---------- 警告：孤立车站、连通性（并查集） ----------
    let mut warnings = Vec::new();
    for st in &stations {
        if st.routes.is_empty() {
            warnings.push(format!("车站“{}”不属于任何线路（孤立顶点）", st.name));
        }
    }
    let mut dsu = Dsu::new(stations.len());
    for r in &routes {
        for w in r.stations.windows(2) {
            dsu.union(w[0], w[1]);
        }
    }
    if dsu.set_count() > 1 {
        warnings.push(format!("路网不连通：共有 {} 个连通分量，部分站点之间将不可达", dsu.set_count()));
    }

    Ok(Network {
        name,
        stations,
        routes,
        transfer_s,
        default_transfer_s,
        entry_s,
        exit_s,
        peaks,
        name_index,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINI: &str = "
[meta]
name = 测试网
peak = 07:00-09:00
[station]
A a 0 0 E
B b 1 0
C c 2 0 N
D d 3 0
[route]
code = X
color = #FF0000   # 红色
A B 1.0
B C 2.0
[transfer]
";

    #[test]
    fn parses_minimal_network() {
        let n = parse_network(MINI).expect("应能解析");
        assert_eq!(n.stations.len(), 4);
        assert_eq!(n.routes[0].stations, vec![0, 1, 2]);
        assert_eq!(n.routes[0].color, [255, 0, 0]);
        assert_eq!(n.routes[0].seg_m, vec![1000, 2000]);
        assert!(n.warnings.iter().any(|w| w.contains("孤立")));
        assert!(n.is_peak(8 * 3600));
        assert!(!n.is_peak(10 * 3600));
    }

    #[test]
    fn reports_line_numbers() {
        let bad = MINI.replace("B C 2.0", "A C 2.0");
        let e = parse_network(&bad).unwrap_err();
        assert!(e.msg.contains("首尾相接"), "{e}");
        let bad2 = MINI.replace("B C 2.0", "B Z 2.0");
        let e2 = parse_network(&bad2).unwrap_err();
        assert!(e2.msg.contains("未定义的车站"), "{e2}");
        assert!(e2.line > 0);
    }
}
