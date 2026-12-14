//! 广州地铁计程票价
//!
//! 规则：起步 4 公里内 2 元；4～12 公里每递增 4 公里加 1 元；
//! 12～24 公里每递增 6 公里加 1 元；24 公里以上每递增 8 公里加 1 元。
//!
//! 地铁票价按 **进出站两站之间的最短路径里程** 计费，与乘客实际绕行的路线无关——
//! 这本身就是最短路算法在票务清分中的真实应用。

/// 计算票价（元）
pub fn guangzhou_fare(dist_m: u32) -> u32 {
    let up = |x: u32, step: u32| x.div_ceil(step);
    match dist_m {
        0..=4000 => 2,
        4001..=12000 => 2 + up(dist_m - 4000, 4000),
        12001..=24000 => 4 + up(dist_m - 12000, 6000),
        _ => 6 + up(dist_m - 24000, 8000),
    }
}

/// 票价信息
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fare {
    /// 计费里程（两站最短路径，米）
    pub dist_m: u32,
    /// 票价（元）
    pub yuan: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fare_table() {
        assert_eq!(guangzhou_fare(0), 2);
        assert_eq!(guangzhou_fare(4000), 2);
        assert_eq!(guangzhou_fare(4001), 3);
        assert_eq!(guangzhou_fare(8000), 3);
        assert_eq!(guangzhou_fare(12000), 4);
        assert_eq!(guangzhou_fare(18000), 5);
        assert_eq!(guangzhou_fare(24000), 6);
        assert_eq!(guangzhou_fare(24001), 7);
        assert_eq!(guangzhou_fare(40000), 8);
    }
}
