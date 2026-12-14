//! 图形界面与命令行共用的工具：数据文件定位与载入、行程转文字步骤。

use metro_core::clock::{fmt_duration, fmt_hhmm};
use metro_core::{Engine, Journey, BUILTIN_DATA};
use std::path::{Path, PathBuf};

/// 默认数据文件名
pub const DATA_FILE: &str = "guangzhou.metro";

/// 载入结果
pub struct Loaded {
    pub engine: Engine,
    /// 数据来源描述（文件路径或“内置数据”）
    pub source: String,
    /// 需要提示用户的信息（如数据文件有误、未找到文件）
    pub notice: Option<String>,
}

/// 依次查找数据文件的候选位置：程序目录/data、程序目录、当前目录/data、当前目录
pub fn candidate_paths() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            v.push(dir.join("data").join(DATA_FILE));
            v.push(dir.join(DATA_FILE));
            // cargo run 时程序位于 target/<profile>/ 下
            v.push(dir.join("../../data").join(DATA_FILE));
        }
    }
    v.push(PathBuf::from("data").join(DATA_FILE));
    v.push(PathBuf::from(DATA_FILE));
    v
}

/// 载入路网：优先读取外部数据文件；文件不存在或有误时退回内置数据并给出提示
pub fn load(explicit: Option<&Path>) -> Loaded {
    let builtin = |notice: String| Loaded {
        engine: Engine::from_text(BUILTIN_DATA).expect("内置数据必然有效"),
        source: "内置数据".to_string(),
        notice: Some(notice),
    };
    let paths: Vec<PathBuf> = match explicit {
        Some(p) => vec![p.to_path_buf()],
        None => candidate_paths(),
    };
    // 单个 exe 也能直接运行：首次启动若找不到数据文件，就在程序旁边生成 data/guangzhou.metro，
    // 之后照常从这个文件读取（满足“地图数据存放在文件中、启动时自动读取”），用户也可以用记事本修改它。
    if explicit.is_none() && !paths.iter().any(|p| p.is_file()) {
        if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("data"))) {
            let file = dir.join(DATA_FILE);
            if std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&file, BUILTIN_DATA).is_ok() {
                let mut loaded = load(Some(&file));
                loaded.notice.get_or_insert_with(|| {
                    format!("首次运行：已在程序旁边生成数据文件 {}，以后启动都会自动读取它，可用记事本修改。", loaded.source)
                });
                return loaded;
            }
        }
    }
    if let Some(p) = paths.iter().find(|p| p.is_file()) {
        return match Engine::load_file(p) {
            Ok(engine) => {
                let notice = (!engine.net.warnings.is_empty()).then(|| engine.net.warnings.join("；"));
                let shown = p.canonicalize().unwrap_or_else(|_| p.clone());
                let shown = shown.display().to_string().trim_start_matches(r"\\?\").to_string();
                Loaded { engine, source: shown, notice }
            }
            Err(e) => builtin(format!("{e}\n已改用内置数据。")),
        };
    }
    builtin(format!("未找到数据文件 {DATA_FILE}（应放在程序同目录的 data 文件夹中），已改用内置数据。"))
}

/// 行程中的一步
#[derive(Debug, Clone)]
pub struct Step {
    pub clock: u32,
    pub kind: StepKind,
    pub title: String,
    pub detail: String,
    /// 乘车步骤所乘线路
    pub route: Option<usize>,
    /// 乘车步骤经过的车站
    pub stations: Vec<usize>,
}

/// 步骤类型
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    Enter,
    Ride,
    Transfer,
    Exit,
    Warning,
}

/// 把行程转换为可读步骤
pub fn steps(e: &Engine, j: &Journey) -> Vec<Step> {
    let net = &e.net;
    let mut out = vec![Step {
        clock: j.depart_clock,
        kind: StepKind::Enter,
        title: format!("在 {} 进站", net.name(j.origin)),
        detail: format!("进站安检约 {}", fmt_duration(net.entry_s)),
        route: None,
        stations: Vec::new(),
    }];
    for (i, leg) in j.legs.iter().enumerate() {
        if i > 0 {
            let t = &j.transfers[i - 1];
            out.push(Step {
                clock: j.legs[i - 1].alight_clock,
                kind: StepKind::Transfer,
                title: format!("在 {} 下车，换乘 {}", net.name(t.station), net.routes[t.to_route].name),
                detail: format!("站内换乘步行约 {}", fmt_duration(t.walk_s)),
                route: Some(t.to_route),
                stations: Vec::new(),
            });
        }
        let n = leg.stations.len() - 1;
        out.push(Step {
            clock: leg.board_clock,
            kind: StepKind::Ride,
            title: format!("乘 {}（{}）", net.routes[leg.route].name, net.direction_text(leg.route, leg.dir)),
            detail: format!(
                "{} 站 · {:.1} km · 候车约 {} · {} 下车",
                n,
                leg.dist_m as f64 / 1000.0,
                fmt_duration(leg.wait_s),
                net.name(*leg.stations.last().expect("段非空")),
            ),
            route: Some(leg.route),
            stations: leg.stations.clone(),
        });
    }
    out.push(Step {
        clock: j.arrive_clock,
        kind: StepKind::Exit,
        title: format!("到达 {}，出站", net.name(j.dest)),
        detail: format!("全程 {}", fmt_duration(j.total_s)),
        route: None,
        stations: Vec::new(),
    });
    for leg in &j.legs {
        if leg.last_train_margin_s < 15 * 60 {
            out.push(Step {
                clock: leg.board_clock,
                kind: StepKind::Warning,
                title: "末班车提醒".to_string(),
                detail: format!(
                    "在 {} 乘坐的{}已接近末班车（余量约 {}），请抓紧时间",
                    net.name(leg.stations[0]),
                    net.routes[leg.route].name,
                    fmt_duration(leg.last_train_margin_s.max(0) as u32)
                ),
                route: Some(leg.route),
                stations: Vec::new(),
            });
        }
    }
    out
}

/// 一句话概要
pub fn summary(j: &Journey) -> String {
    format!(
        "{} · 换乘 {} 次 · {} 站 · {:.1} km · {}→{}",
        fmt_duration(j.total_s),
        j.n_transfers,
        j.n_stops,
        j.dist_m as f64 / 1000.0,
        fmt_hhmm(j.depart_clock),
        fmt_hhmm(j.arrive_clock)
    )
}

/// 线路走向文字，如“1号线 → 2号线 → 3号线北延段”
pub fn route_chain(e: &Engine, j: &Journey) -> String {
    j.legs.iter().map(|l| e.net.routes[l.route].name.as_str()).collect::<Vec<_>>().join(" → ")
}

/// 车站序列压缩显示（过长时省略中间）
pub fn station_chain(e: &Engine, stations: &[usize], max: usize) -> String {
    let names: Vec<&str> = stations.iter().map(|&s| e.net.name(s)).collect();
    if names.len() <= max {
        names.join(" › ")
    } else {
        let head = names[..max / 2].join(" › ");
        let tail = names[names.len() - (max - max / 2)..].join(" › ");
        format!("{head} › …（{}站）… › {tail}", names.len() - max)
    }
}

/// 整个行程的纯文本（用于复制、终端输出）
pub fn journey_text(e: &Engine, j: &Journey) -> String {
    let mut s = format!("{} → {}\n{}\n", e.net.name(j.origin), e.net.name(j.dest), summary(j));
    for st in steps(e, j) {
        s.push_str(&format!("{}  {}  （{}）\n", fmt_hhmm(st.clock), st.title, st.detail));
        if st.kind == StepKind::Ride {
            s.push_str(&format!("       {}\n", station_chain(e, &st.stations, 30)));
        }
    }
    s
}
