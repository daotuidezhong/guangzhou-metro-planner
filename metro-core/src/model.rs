//! 路网数据模型：车站、运营线路（交路）、换乘配置、时段参数。

use std::collections::HashMap;

/// 站名在示意图上的标注方位
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelSide {
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
}

impl LabelSide {
    /// 从文件中的方位字符串解析
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.to_ascii_uppercase().as_str() {
            "N" => Self::N,
            "S" => Self::S,
            "E" => Self::E,
            "W" => Self::W,
            "NE" => Self::NE,
            "NW" => Self::NW,
            "SE" => Self::SE,
            "SW" => Self::SW,
            _ => return None,
        })
    }

    /// 方位对应的单位偏移向量（x 向右，y 向下）
    pub fn offset(self) -> (f32, f32) {
        match self {
            Self::N => (0.0, -1.0),
            Self::S => (0.0, 1.0),
            Self::E => (1.0, 0.0),
            Self::W => (-1.0, 0.0),
            Self::NE => (0.75, -0.75),
            Self::NW => (-0.75, -0.75),
            Self::SE => (0.75, 0.75),
            Self::SW => (-0.75, 0.75),
        }
    }
}

/// 车站（图的顶点）
#[derive(Debug, Clone)]
pub struct Station {
    pub id: usize,
    pub name: String,
    /// 带空格的拼音，如 "gong yuan qian"
    pub pinyin: String,
    /// 紧凑拼音，如 "gongyuanqian"
    pub pinyin_compact: String,
    /// 拼音首字母，如 "gyq"
    pub initials: String,
    pub x: f32,
    pub y: f32,
    pub label: LabelSide,
    /// 经过本站的线路：(线路编号, 本站在该线路中的序号)
    pub routes: Vec<(usize, usize)>,
}

impl Station {
    /// 是否为换乘站
    pub fn is_interchange(&self) -> bool {
        self.routes.len() > 1
    }
}

/// 一条运营线路（交路）：车站按行车顺序排列
#[derive(Debug, Clone)]
pub struct Route {
    pub id: usize,
    /// 线路代码，如 "1"、"3N"
    pub code: String,
    /// 显示名，如 "3号线北延段"
    pub name: String,
    pub color: [u8; 3],
    /// 旅行速度 km/h
    pub speed_kmh: f64,
    /// 每站停站时间（秒）
    pub dwell_s: u32,
    /// 高峰/平峰发车间隔（秒）
    pub headway_peak_s: u32,
    pub headway_off_s: u32,
    /// 始发站首班 / 末班发车时刻（秒）
    pub first_s: u32,
    pub last_s: u32,
    /// 按行车顺序排列的车站编号
    pub stations: Vec<usize>,
    /// 第 i 个区间（stations[i] → stations[i+1]）的距离（米）
    pub seg_m: Vec<u32>,
    /// 第 i 个区间的运行时间（秒，含停站）
    pub ride_s: Vec<u32>,
}

impl Route {
    /// 车站在本线路中的序号
    pub fn index_of(&self, station: usize) -> Option<usize> {
        self.stations.iter().position(|&s| s == station)
    }

    /// 方向 dir 的终点站：dir=0 往线路末端，dir=1 往线路起端
    pub fn terminal(&self, dir: u8) -> usize {
        if dir == 0 {
            *self.stations.last().expect("线路至少两站")
        } else {
            self.stations[0]
        }
    }

    /// 线路总长（米）
    pub fn length_m(&self) -> u32 {
        self.seg_m.iter().sum()
    }

    /// 方向 dir 上，从始发站到第 idx 站的累计运行时间（秒）。
    /// 用于推算“首/末班车经过某站的时刻”。
    pub fn offset_s(&self, dir: u8, idx: usize) -> u32 {
        if dir == 0 {
            self.ride_s[..idx].iter().sum()
        } else {
            self.ride_s[idx..].iter().sum()
        }
    }
}

/// 整个路网
#[derive(Debug, Clone)]
pub struct Network {
    pub name: String,
    pub stations: Vec<Station>,
    pub routes: Vec<Route>,
    /// 换乘步行时间：(车站, 来自线路, 去往线路) → 秒
    pub transfer_s: HashMap<(usize, usize, usize), u32>,
    pub default_transfer_s: u32,
    /// 进站 / 出站步行时间（秒）
    pub entry_s: u32,
    pub exit_s: u32,
    /// 高峰时段 [开始, 结束)（秒）
    pub peaks: Vec<(u32, u32)>,
    /// 站名 → 编号
    pub name_index: HashMap<String, usize>,
    /// 载入时产生的警告
    pub warnings: Vec<String>,
}

impl Network {
    /// 按站名查找车站编号
    pub fn station_id(&self, name: &str) -> Option<usize> {
        self.name_index.get(name.trim()).copied()
    }

    /// 站名
    pub fn name(&self, s: usize) -> &str {
        &self.stations[s].name
    }

    /// 在车站 s 由线路 r1 换乘到 r2 的步行时间（秒）
    pub fn transfer_time(&self, s: usize, r1: usize, r2: usize) -> u32 {
        self.transfer_s.get(&(s, r1, r2)).copied().unwrap_or(self.default_transfer_s)
    }

    /// 某时刻是否处于高峰时段
    pub fn is_peak(&self, clock: u32) -> bool {
        let c = clock % crate::clock::DAY;
        self.peaks.iter().any(|&(a, b)| c >= a && c < b)
    }

    /// 某时刻线路 r 的发车间隔（秒）
    pub fn headway(&self, r: usize, clock: u32) -> u32 {
        let route = &self.routes[r];
        if self.is_peak(clock) {
            route.headway_peak_s
        } else {
            route.headway_off_s
        }
    }

    /// 区间总数
    pub fn segment_count(&self) -> usize {
        self.routes.iter().map(|r| r.seg_m.len()).sum()
    }

    /// 线网总长（米）
    pub fn total_length_m(&self) -> u32 {
        self.routes.iter().map(|r| r.length_m()).sum()
    }

    /// 换乘站数量
    pub fn interchange_count(&self) -> usize {
        self.stations.iter().filter(|s| s.is_interchange()).count()
    }

    /// 查找连接两站的区间：(线路, 区间序号)
    pub fn segment_between(&self, a: usize, b: usize) -> Option<(usize, usize)> {
        for r in &self.routes {
            for i in 0..r.seg_m.len() {
                let (x, y) = (r.stations[i], r.stations[i + 1]);
                if (x == a && y == b) || (x == b && y == a) {
                    return Some((r.id, i));
                }
            }
        }
        None
    }

    /// 方向描述，如“往 广州东站 方向”
    pub fn direction_text(&self, r: usize, dir: u8) -> String {
        format!("往 {} 方向", self.name(self.routes[r].terminal(dir)))
    }

    /// 某线路某方向首班/末班车经过第 idx 站的时刻
    pub fn service_window(&self, r: usize, dir: u8, idx: usize) -> (u32, u32) {
        let route = &self.routes[r];
        let off = route.offset_s(dir, idx);
        (route.first_s + off, route.last_s + off)
    }
}
